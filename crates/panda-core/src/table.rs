//! Tables in the text (DESIGN.md, "Tables in the text"): the operations
//! that the editor's helpers in a grid table ask for, done on pandadown's
//! table model (`pandadown::table`), and the edit each makes of the text.
//!
//! A request names a place in the text (`at`, where the cursor is) and an
//! [`Op`]; the answer is an [`Edit`]: one range of the text and what
//! replaces it, and where the cursor goes. Nothing here changes a
//! document: the page applies the edit as one transaction of its own (one
//! step of undo) and pushes it as any typing. The same requests serve the
//! table editor (DESIGN.md, "The table editor"): [`Op::Read`] gives the
//! table as cells, an operation can name its cell by row and column instead
//! of by the cursor, and with [`Request::keep_pipe`] a pipe table is
//! changed too, written as a pipe table again where it still fits one.
//!
//! Places are bytes of the text here; [`answer`] takes and gives UTF-16
//! code units, as the protocol does.

use std::ops::Range;

use pandadown::Options;
use pandadown::panir::Alignment;
use pandadown::table::{self, Caption, Cell, Misfit, PartKind, Table, TableError, TableKind};
use serde::{Deserialize, Serialize};

use crate::render::Extensions;

/// The most rows of a table in a note that its commands and the table
/// editor work on (DESIGN, "The table editor": measured in the grid, which
/// draws the rows in view of a large one, but all of one with cells merged
/// across rows; a CSV file's has its own bounds, `csv.rs`).
pub const MAX_ROWS: usize = 5_000;
/// The most cells (rows by columns) of such a table.
pub const MAX_CELLS: usize = 10_000;

/// An alignment as the protocol names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Default,
    Left,
    Center,
    Right,
}

impl Align {
    fn of(a: Alignment) -> Align {
        match a {
            Alignment::AlignLeft => Align::Left,
            Alignment::AlignCenter => Align::Center,
            Alignment::AlignRight => Align::Right,
            Alignment::AlignDefault => Align::Default,
        }
    }

    fn alignment(self) -> Alignment {
        match self {
            Align::Left => Alignment::AlignLeft,
            Align::Center => Alignment::AlignCenter,
            Align::Right => Alignment::AlignRight,
            Align::Default => Alignment::AlignDefault,
        }
    }
}

/// What is asked of the table at a place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum Op {
    /// The table as cells ([`Model`]); no edit.
    Read,
    /// `from..to` of the text (one cell's) replaced by `text`, in the
    /// cell's text: typing, deleting, pasting, a line break. Places in the
    /// cell's padding count as the end of its line's text, places in the
    /// space after its left side as the line's start. A deletion of the
    /// space or the side next to a line's text (Backspace at a cell's line
    /// start, Delete at its end) joins that line with the cell's line
    /// before or after, or does nothing at the cell's first or last line.
    /// The cursor goes after `text`, or `cursor` units into it (a bracket
    /// that closes itself: between the two).
    Replace {
        from: u32,
        to: u32,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<u32>,
    },
    /// The next cell in reading order (row by row), its text's end; after
    /// the last, a new row.
    Next,
    /// The cell before, its text's end; at the first, nothing.
    Previous,
    /// The table written again as an aligned grid table.
    Realign,
    InsertRow {
        below: bool,
    },
    DeleteRow,
    /// The cell's row and the `rows - 1` rows below it deleted (a CSV
    /// file's grid, for a selection of several rows; DESIGN, "A windowed
    /// grid").
    DeleteRows {
        rows: usize,
    },
    MoveRow {
        down: bool,
    },
    InsertColumn {
        right: bool,
    },
    DeleteColumn,
    MoveColumn {
        right: bool,
    },
    Align {
        align: Align,
    },
    /// A pipe table written as a grid table (the one operation that acts
    /// on a pipe table).
    ToGrid,
    /// A cell's text set whole (the table editor's).
    SetText {
        text: String,
    },
    /// A block of values (rows of cells) put from the cell on, as a
    /// spreadsheet's paste (the table editor's): each value a cell's text,
    /// the table grown where the block goes past its edge; one edit.
    Paste {
        cells: Vec<Vec<String>>,
    },
    /// The cells of `rows` by `cols` from the cell merged (the table
    /// editor's).
    Merge {
        rows: usize,
        cols: usize,
    },
    /// The cell split into cells of one row and column (the table
    /// editor's).
    Split,
    /// A new grid table of two columns, a head row and a body row, where
    /// the cursor is (not in a table); the cursor in its first cell.
    New,
    /// The cell's row moved into the head (as its last row), the body or
    /// the foot (as its first): the table editor's.
    Part {
        part: PartName,
    },
    /// The table's caption set (one line, without its `Table:`), or taken
    /// away (empty): the table editor's. A new one goes after the table.
    Caption {
        text: String,
    },
}

/// A part of a table as the protocol names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartName {
    Head,
    Body,
    Foot,
}

impl PartName {
    fn kind(self) -> PartKind {
        match self {
            PartName::Head => PartKind::Head,
            PartName::Body => PartKind::Body,
            PartName::Foot => PartKind::Foot,
        }
    }
}

/// A request: the place, the cell (by its row and column, for a page
/// that knows it; else the one at `at`), and the operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub at: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<[usize; 2]>,
    pub op: Op,
    /// The table editor's: the operations act on a pipe table too, which
    /// is written as a pipe table again where it still fits one, and as a
    /// grid table otherwise (the answer's `became-grid` says why).
    #[serde(default, rename = "keep-pipe", skip_serializing_if = "is_false")]
    pub keep_pipe: bool,
    /// The answer holds the table as cells after the edit (`table`).
    #[serde(default, rename = "read-after", skip_serializing_if = "is_false")]
    pub read_after: bool,
    /// A CSV file's grid: the rows and columns the answer's table holds
    /// (DESIGN, "A windowed grid"); a note's table is answered whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowAsk>,
}

/// The rows and columns of a CSV file's table that an answer is to hold:
/// `rows` rows from the row `row` (or from the row that holds the body's
/// line `line`, counting the lines of the body's rows from 0; or around
/// the answer's cell), and the columns `columns[0]..columns[1]`. An
/// operation's answer moves the window the least to hold its cell (a
/// `read`'s is where it was asked); every answer's is made smaller to
/// hold at most `csv::MAX_ANSWER_CELLS` cells.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowAsk {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    pub rows: usize,
    pub columns: [usize; 2],
}

/// The part of a CSV file's table that an answer holds: the cells of the
/// head row (row 0) and of the rows `rows[0]..rows[1]` (body rows), in
/// the columns `columns[0]..columns[1]`; `before`, the lines of the body
/// rows before `rows[0]`, and `lines`, of all the body rows (a row is as
/// many lines as its cell of the most lines), for the page to give every
/// row its height without having it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub rows: [usize; 2],
    pub columns: [usize; 2],
    pub before: usize,
    pub lines: usize,
    /// The lines of each of the window's body rows.
    pub heights: Vec<usize>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// What a request asks besides its operation ([`Request::keep_pipe`],
/// [`Request::read_after`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub keep_pipe: bool,
    pub read_after: bool,
}

/// One range of the text and what replaces it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub from: u32,
    pub to: u32,
    pub insert: String,
}

/// A table as cells, for a page (`read`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    /// `grid` or `pipe`.
    pub kind: String,
    pub columns: Vec<ModelColumn>,
    /// The parts in order (`head`, `body`, `foot`) and their rows.
    pub parts: Vec<ModelPart>,
    pub rows: usize,
    pub cells: Vec<ModelCell>,
    /// Where the table (with its caption) is in the text.
    pub from: u32,
    pub to: u32,
    /// Its caption, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<ModelCaption>,
    /// A CSV file's: the part of the table the cells are (the columns'
    /// `width` is then their widest line's characters, at most
    /// `csv::WIDTH_MOST`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<Box<Window>>,
}

/// A caption as a page shows it: its text on one line, without its
/// `Table:` or `:`, and whether it comes before the table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCaption {
    pub text: String,
    pub before: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelColumn {
    pub align: Align,
    pub width: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPart {
    pub kind: String,
    pub rows: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCell {
    pub row: usize,
    pub col: usize,
    pub rows: usize,
    pub cols: usize,
    pub text: String,
}

/// The answer: an edit and the cursor after it (`anchor`, `head`, in the
/// text after the edit), and the cell it is in; or the table (`read`).
/// An operation with nothing to do (Shift-Tab in the first cell) has no
/// edit and gives the cursor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<Edit>,
    /// (always there, so that the protocol's answers, read back, tell
    /// this one from the others)
    #[serde(deserialize_with = "Option::deserialize")]
    pub cursor: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<[usize; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<Model>,
    /// A pipe table written as a grid table by this edit (`keep-pipe`):
    /// what the pipe table could not hold, in words ("merged cells").
    #[serde(
        default,
        rename = "became-grid",
        skip_serializing_if = "Option::is_none"
    )]
    pub became_grid: Option<String>,
    /// Then, the cells (row, column) whose text may not read as it did
    /// (pandadown's `grid_misfits`: an image alone, `---` alone, raw HTML
    /// that begins a block).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub misfits: Vec<[usize; 2]>,
    /// With the table (`read`, `read-after`): where the lines of the
    /// answer's cell are in the text (after the edit), when its text is
    /// exactly theirs joined by line breaks: the table editor finds the
    /// formula at a cell's caret in the text's spans by them.
    #[serde(default, rename = "cell-lines", skip_serializing_if = "Vec::is_empty")]
    pub cell_lines: Vec<[u32; 2]>,
}

/// Why nothing was done, in words for the person (the status line).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused(pub String, pub bool);

impl Refused {
    /// Refused, in these words.
    pub fn new(why: impl Into<String>) -> Refused {
        Refused(why.into(), false)
    }

    /// Refused for the table's size (the second field; the protocol's
    /// `table-too-large`): the page then shows the text, saying why.
    pub fn too_large(why: impl Into<String>) -> Refused {
        Refused(why.into(), true)
    }
}

fn refuse<T>(why: &str) -> Result<T, Refused> {
    Err(Refused::new(why.to_owned()))
}

/// [`apply`] with the protocol's places (UTF-16 code units).
pub fn answer(text: &str, ext: Extensions, req: &Request) -> Result<Answer, Refused> {
    let byte =
        |u: u32| byte_of(text, u).ok_or_else(|| Refused::new("That place is not in the text."));
    let at = byte(req.at)?;
    let op = match &req.op {
        Op::Replace {
            from, to, text: t, ..
        } => ByteOp::Replace(byte(*from)?, byte(*to)?, t.clone()),
        op => ByteOp::Other(op.clone()),
    };
    let flags = Flags {
        keep_pipe: req.keep_pipe,
        read_after: req.read_after,
    };
    let done = apply_with(text, ext, at, req.cell, &op, flags)?;
    let mut out = Answer {
        edit: None,
        cursor: None,
        cell: done.cell,
        table: done.table,
        became_grid: done.became_grid,
        misfits: done.misfits,
        cell_lines: Vec::new(),
    };
    let lines = |t: &str| {
        done.cell_lines
            .iter()
            .map(|r| [units_of(t, r.start), units_of(t, r.end)])
            .collect()
    };
    if let Some((range, insert)) = done.edit {
        let after = format!("{}{}{}", &text[..range.start], insert, &text[range.end..]);
        out.cell_lines = lines(&after);
        // (a cursor asked for inside the text typed: back from its end by
        // what follows it there, as the cell is given it)
        let back = match &req.op {
            Op::Replace {
                text: t,
                cursor: Some(c),
                ..
            } => byte_of(t, *c).map_or(0, |b| units_of(&typed_text(&t[b..]), usize::MAX)),
            _ => 0,
        };
        out.cursor = done.cursor.map(|[a, h]| {
            let (a, h) = (units_of(&after, a), units_of(&after, h));
            [a.saturating_sub(back), h.saturating_sub(back)]
        });
        out.edit = Some(Edit {
            from: units_of(text, range.start),
            to: units_of(text, range.end),
            insert,
        });
    } else {
        out.cursor = done
            .cursor
            .map(|[a, h]| [units_of(text, a), units_of(text, h)]);
        out.cell_lines = lines(text);
    }
    Ok(out)
}

/// An operation with its places in bytes.
#[derive(Clone, Debug)]
pub enum ByteOp {
    Replace(usize, usize, String),
    Other(Op),
}

/// What an operation did, in bytes: the range of the text replaced and
/// its replacement, the cursor in the text after it (or in the text as it
/// is, with no edit), the cell the cursor is in, the table (`read`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub edit: Option<(Range<usize>, String)>,
    pub cursor: Option<[usize; 2]>,
    pub cell: Option<[usize; 2]>,
    pub table: Option<Model>,
    pub became_grid: Option<String>,
    pub misfits: Vec<[usize; 2]>,
    /// [`Answer::cell_lines`], in bytes.
    pub cell_lines: Vec<Range<usize>>,
}

/// The byte of a UTF-16 place, if it is one of the text's (not inside a
/// character).
pub fn byte_of(text: &str, units: u32) -> Option<usize> {
    let mut u = 0u32;
    for (i, c) in text.char_indices() {
        if u == units {
            return Some(i);
        }
        if u > units {
            return None;
        }
        u += c.len_utf16() as u32;
    }
    (u == units).then_some(text.len())
}

/// The UTF-16 place of a byte.
pub fn units_of(text: &str, byte: usize) -> u32 {
    let mut b = byte.min(text.len());
    while !text.is_char_boundary(b) {
        b -= 1;
    }
    let s = &text[..b];
    if s.is_ascii() {
        s.len() as u32
    } else {
        s.encode_utf16().count() as u32
    }
}

/// Does `op` at byte `at` (or on `cell`) of `text`.
pub fn apply(
    text: &str,
    ext: Extensions,
    at: usize,
    cell: Option<[usize; 2]>,
    op: &ByteOp,
) -> Result<Done, Refused> {
    apply_with(text, ext, at, cell, op, Flags::default())
}

/// [`apply`] with the table editor's [`Flags`].
pub fn apply_with(
    text: &str,
    ext: Extensions,
    at: usize,
    cell: Option<[usize; 2]>,
    op: &ByteOp,
    flags: Flags,
) -> Result<Done, Refused> {
    let opts = Options::new(ext);
    if let ByteOp::Other(Op::New) = op {
        return new_table(text, &opts, at);
    }
    // typing outside a cell of a grid table the model reads (in a border,
    // in a crooked table): the text as typed
    let plain = || match op {
        ByteOp::Replace(from, to, insert) => Some(Done {
            edit: Some((*from..*to, insert.clone())),
            cursor: Some([from + insert.len(), from + insert.len()]),
            ..Done::default()
        }),
        ByteOp::Other(_) => None,
    };
    let Some(t) = table::table_at(text, at, &opts) else {
        return plain()
            .ok_or_else(|| Refused::new("There is no table here that can be read as cells."));
    };
    // a table above the bound (pandadown pads a pipe table's short rows
    // to its width, and ends the table where the padding would pass
    // 200,000 cells: a 24 KB table 3,000 columns wide is 67 rows, 201,000
    // cells, not the 9 million of its 3,000 lines; read in about 0.1 s and
    // tens of MB): counted before the model is built;
    // typed as text, every other operation refused in words (DESIGN,
    // "Security rules"; the CSV's bound, measured in the grid)
    let (rows, cells) = (t.rows.len(), t.rows.len().saturating_mul(t.columns.len()));
    if rows > MAX_ROWS || cells > MAX_CELLS {
        return plain().ok_or_else(|| {
            Refused::too_large(format!(
                "This table is too large for the table’s commands ({rows} rows, {cells} cells; they work on up to {MAX_ROWS} rows and {MAX_CELLS} cells): it is edited as text."
            ))
        });
    }
    if let ByteOp::Other(Op::Read) = op {
        let layout = Layout::of(text, &t);
        let place = match t.kind {
            TableKind::Grid => layout.as_ref().and_then(|l| l.place(&t, at)),
            TableKind::Pipe => Some(pipe_place(text, &t, at)),
        };
        // (a cell asked for: the cursor at its text's end, where the
        // table editor leaves it when it closes)
        let k = match cell {
            Some([r, c]) => t.cell_covering(r, c),
            None => place.map(|p| p.cell),
        };
        let cursor = match (cell, k) {
            (Some(_), Some(k)) => cell_end(text, &t, layout.as_ref(), k).unwrap_or(at),
            _ => at,
        };
        return Ok(Done {
            table: Some(model(text, &t)),
            cell: k.map(|k| [t.cells[k].row, t.cells[k].col]),
            cursor: Some([cursor, cursor]),
            cell_lines: k.map_or_else(Vec::new, |k| lines_of(text, &t, k)),
            ..Done::default()
        });
    }
    let to_grid = matches!(op, ByteOp::Other(Op::ToGrid));
    // (converting is converting)
    let flags = Flags {
        keep_pipe: flags.keep_pipe && !to_grid,
        ..flags
    };
    if t.kind == TableKind::Pipe && !to_grid && !flags.keep_pipe {
        return refuse(
            "This is a pipe table: the table’s commands work in grid tables (convert it first).",
        );
    }
    if t.kind == TableKind::Grid && to_grid {
        return refuse("This is a grid table already.");
    }
    // the cell the operation is at, and the place in its text
    let layout = match t.kind {
        TableKind::Grid => Layout::of(text, &t),
        TableKind::Pipe => None,
    };
    let place = match (cell, &layout) {
        (Some([r, c]), _) => match t.cell_covering(r, c) {
            Some(i) => Place {
                cell: i,
                line: 0,
                offset: source_text(text, &t.cells[i]).len(),
                row: r,
                beyond: 0,
            },
            None => return refuse("That cell is not in the table."),
        },
        (None, Some(l)) => match l.place(&t, at) {
            Some(p) => p,
            None => {
                return plain().ok_or_else(|| Refused::new("The cursor is not in a cell."));
            }
        },
        (None, None) => pipe_place(text, &t, at),
    };
    let (r0, c0) = (t.cells[place.cell].row, t.cells[place.cell].col);
    let (rs, cs) = (t.cells[place.cell].row_span, t.cells[place.cell].col_span);
    let nrows = t.rows.len();
    let ncols = t.columns.len();
    let base = sourced(text, &t);
    let model_err = |e: TableError, what: &str| Refused::new(why(&e, what));
    // the new table, and the cursor: a cell (row, column) and a place in
    // its text (`None`: the text's end)
    // (the text the cell is given, where the cursor's place is counted in
    // it: the reader would leave out a blank line typed at its end)
    let mut intended: Option<String> = None;
    // (a caption set: the text it must read back with)
    let mut caption: Option<String> = None;
    let (new, target, offset): (Table, (usize, usize), Option<usize>) = match op {
        ByteOp::Replace(from, to, insert) => {
            let Some(l) = &layout else {
                return refuse("This table’s lines cannot be followed.");
            };
            let (cell_text, a, b) = l.replacing(&t, text, (*from, *to, at), place.cell)?;
            let insert = typed_text(insert);
            let mut s = cell_text.clone();
            s.replace_range(a..b, &insert);
            // (nothing of the cell's text changes: a deletion of padding
            // with no line to join; the table is left as it is)
            if s == source_text(text, &t.cells[place.cell]) {
                return Ok(Done {
                    cursor: Some([at, at]),
                    cell: Some([r0, c0]),
                    ..Done::default()
                });
            }
            let n = base
                .set_text(r0, c0, &s)
                .map_err(|e| model_err(e, "cell"))?;
            intended = Some(s);
            (n, (r0, c0), Some(a + insert.len()))
        }
        ByteOp::Other(op) => match op {
            Op::Read | Op::New | Op::Replace { .. } => unreachable!(),
            Op::Part { part } => {
                let r = place.row;
                let kind = part.kind();
                let Some((k, _)) = t.part_of(r) else {
                    return refuse("There is no row there.");
                };
                let from = t.parts[k].kind;
                if from == kind {
                    return refuse(match kind {
                        PartKind::Head => "The row is a head row already.",
                        PartKind::Body => "The row is a body row already.",
                        PartKind::Foot => "The row is a foot row already.",
                    });
                }
                let n = base.move_row_to(r, kind).map_err(|e| model_err(e, "row"))?;
                // where the model puts it (its `move_row_to`)
                let rows_of = |k: PartKind| -> usize {
                    t.parts.iter().filter(|p| p.kind == k).map(|p| p.rows).sum()
                };
                let (head, foot) = (rows_of(PartKind::Head), rows_of(PartKind::Foot));
                let to = match (from, kind) {
                    (_, PartKind::Head) => head,
                    (_, PartKind::Foot) => nrows - 1 - foot,
                    (PartKind::Head, _) => head - 1,
                    _ => nrows - foot,
                };
                (n, (to, c0), Some(place.offset))
            }
            Op::Caption { text: s } => {
                let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
                let mut n = base;
                match (&t.caption, s.is_empty()) {
                    (None, true) => {
                        return Ok(Done {
                            cursor: Some([at, at]),
                            cell: Some([r0, c0]),
                            ..Done::default()
                        });
                    }
                    (Some(_), true) => n.caption = None,
                    (Some(c), false) => {
                        n.caption = Some(Caption {
                            text: format!("{}{s}", caption_marker(&c.text)),
                            ..c.clone()
                        });
                    }
                    (None, false) => {
                        let le = &t.line_ending;
                        let blank = t.prefix.trim_end();
                        n.caption = Some(Caption {
                            text: format!("Table: {s}"),
                            range: 0..0,
                            before: false,
                            gap: format!("{le}{blank}{le}{}", t.prefix),
                        });
                    }
                }
                caption = Some(s);
                (n, (r0, c0), Some(place.offset))
            }
            Op::Next | Op::Previous => {
                let i = place.cell;
                let next = matches!(op, Op::Next);
                if next && i + 1 < t.cells.len() {
                    let c = &t.cells[i + 1];
                    return Ok(cursor_at(
                        text,
                        &t,
                        layout.as_ref(),
                        i + 1,
                        None,
                        [c.row, c.col],
                    ));
                }
                if !next && i > 0 {
                    let c = &t.cells[i - 1];
                    return Ok(cursor_at(
                        text,
                        &t,
                        layout.as_ref(),
                        i - 1,
                        None,
                        [c.row, c.col],
                    ));
                }
                if !next {
                    return Ok(cursor_at(
                        text,
                        &t,
                        layout.as_ref(),
                        i,
                        Some(place.offset),
                        [r0, c0],
                    ));
                }
                // after the last cell: a new row
                let n = base.insert_row(nrows).map_err(|e| model_err(e, "row"))?;
                (n, (nrows, 0), None)
            }
            Op::Realign => (base, (r0, c0), Some(place.offset)),
            Op::ToGrid => (base, (r0, c0), Some(place.offset)),
            Op::InsertRow { below } => {
                let at = if *below { r0 + rs } else { place.row.min(r0) };
                let n = base.insert_row(at).map_err(|e| model_err(e, "row"))?;
                (n, (at, c0), None)
            }
            Op::DeleteRow => {
                let r = place.row;
                let n = base.delete_row(r).map_err(|e| model_err(e, "row"))?;
                let to = r.min(n.rows.len() - 1);
                (n, (to, c0), None)
            }
            Op::MoveRow { down } => {
                if rs > 1 {
                    return refuse(&why(&TableError::Crosses, "row"));
                }
                let to = match down {
                    true if r0 + 1 < nrows => r0 + 1,
                    false if r0 > 0 => r0 - 1,
                    true => return refuse("The row is the last already."),
                    false => return refuse("The row is the first already."),
                };
                let n = base.move_row(r0, to).map_err(|e| model_err(e, "row"))?;
                (n, (to, c0), Some(place.offset))
            }
            Op::InsertColumn { right } => {
                let at = if *right { c0 + cs } else { c0 };
                let n = base.insert_column(at).map_err(|e| model_err(e, "column"))?;
                (n, (r0, at), None)
            }
            Op::DeleteColumn => {
                let n = base.delete_column(c0).map_err(|e| model_err(e, "column"))?;
                let to = c0.min(n.columns.len() - 1);
                (n, (r0, to), None)
            }
            Op::MoveColumn { right } => {
                if cs > 1 {
                    return refuse(&why(&TableError::Crosses, "column"));
                }
                let to = match right {
                    true if c0 + 1 < ncols => c0 + 1,
                    false if c0 > 0 => c0 - 1,
                    true => return refuse("The column is the last already."),
                    false => return refuse("The column is the first already."),
                };
                let n = base
                    .move_column(c0, to)
                    .map_err(|e| model_err(e, "column"))?;
                (n, (r0, to), Some(place.offset))
            }
            Op::Align { align } => {
                let mut n = base;
                for c in c0..c0 + cs {
                    n = n
                        .set_align(c, align.alignment())
                        .map_err(|e| model_err(e, "column"))?;
                }
                (n, (r0, c0), Some(place.offset))
            }
            Op::SetText { text: s } => {
                let s = s.replace('\t', "    ").replace('\r', "");
                let n = base
                    .set_text(r0, c0, &s)
                    .map_err(|e| model_err(e, "cell"))?;
                (n, (r0, c0), None)
            }
            Op::Paste { cells } => {
                let n = paste(&base, [r0, c0], cells)?;
                (n, (r0, c0), None)
            }
            Op::Merge { rows, cols } => {
                let n = base
                    .merge(r0, c0, *rows, *cols)
                    .map_err(|e| model_err(e, "cell"))?;
                (n, (r0, c0), None)
            }
            Op::Split => {
                let n = base.split(r0, c0).map_err(|e| model_err(e, "cell"))?;
                (n, (r0, c0), Some(place.offset))
            }
            Op::DeleteRows { .. } => {
                return refuse("A note’s table deletes one row at a time.");
            }
        },
    };
    let _ = cs;
    let want = Want {
        target,
        offset,
        intended: intended.as_deref(),
        caption: caption.as_deref(),
        flags,
        exact: matches!(op, ByteOp::Other(Op::Paste { .. })),
    };
    write(text, &t, &new, &opts, &want)
}

/// A block's rows and columns: its rows, and its longest row's values.
pub(crate) fn block_size(cells: &[Vec<String>]) -> Result<[usize; 2], Refused> {
    match (cells.len(), cells.iter().map(Vec::len).max().unwrap_or(0)) {
        (0, _) | (_, 0) => refuse("There is nothing to paste."),
        (h, w) => Ok([h, w]),
    }
}

/// A pasted value as the text of a note's cell: a line break in it is a
/// hard line break (a blank line parts paragraphs), and in a pipe table a
/// `|` is escaped.
fn pasted_text(value: &str, pipe: bool) -> String {
    let value = value.replace("\r\n", "\n").replace('\r', "\n");
    let mut paragraphs: Vec<Vec<&str>> = vec![Vec::new()];
    for line in value.lines().map(str::trim) {
        match (line.is_empty(), paragraphs.last_mut()) {
            (false, Some(p)) => p.push(line),
            (true, Some(p)) if !p.is_empty() => paragraphs.push(Vec::new()),
            _ => {}
        }
    }
    paragraphs.retain(|p| !p.is_empty());
    let out = paragraphs
        .iter()
        .map(|p| p.join("\\\n"))
        .collect::<Vec<_>>()
        .join("\n\n")
        .replace('\t', "    ");
    if !pipe {
        return out;
    }
    // (a `|` that has no backslash of its own already)
    let mut escaped = String::with_capacity(out.len());
    let mut backslashes = 0;
    for c in out.chars() {
        if c == '|' && backslashes % 2 == 0 {
            escaped.push('\\');
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
        escaped.push(c);
    }
    escaped
}

/// `t` with the block `cells` put from the place `[r0, c0]` on.
fn paste(t: &Table, [r0, c0]: [usize; 2], cells: &[Vec<String>]) -> Result<Table, Refused> {
    let [h, w] = block_size(cells)?;
    let (nrows, ncols) = (t.rows.len(), t.columns.len());
    let (rows, cols) = (nrows.max(r0 + h), ncols.max(c0 + w));
    if rows > MAX_ROWS || rows.saturating_mul(cols) > MAX_CELLS {
        return Err(Refused::new(format!(
            "The table would be too large for the table’s commands ({rows} rows, {cols} columns; they work on up to {MAX_ROWS} rows and {MAX_CELLS} cells): nothing was pasted."
        )));
    }
    // (one value goes into the cell it is pasted on, merged or not)
    let merged = |c: &Cell| {
        (c.row_span > 1 || c.col_span > 1)
            && c.row < r0 + h
            && r0 < c.row + c.row_span
            && c.col < c0 + w
            && c0 < c.col + c.col_span
    };
    if (h, w) != (1, 1) && t.cells.iter().any(merged) {
        return refuse(
            "A merged cell is where the block would go: split it first. Nothing was pasted.",
        );
    }
    let mut n = t.clone();
    // (the first new column and row by the model, which knows what they
    // are; the rest beside them, so that a large block is not a copy of
    // the table for each)
    if cols > ncols {
        n = n
            .insert_column(ncols)
            .map_err(|e| Refused::new(why(&e, "column")))?;
        let column = n.columns[ncols].clone();
        for c in ncols + 1..cols {
            n.columns.push(column.clone());
            n.cells.extend((0..nrows).map(|r| Cell::empty(r, c)));
        }
    }
    if rows > nrows {
        n = n
            .insert_row(nrows)
            .map_err(|e| Refused::new(why(&e, "row")))?;
        let row = n.rows[nrows].clone();
        let (part, _) = n.part_of(nrows).unwrap_or_default();
        for r in nrows + 1..rows {
            n.rows.push(row.clone());
            n.parts[part].rows += 1;
            n.cells.extend((0..cols).map(|c| Cell::empty(r, c)));
        }
    }
    n.cells.sort_by_key(|c| (c.row, c.col));
    let pipe = t.kind == TableKind::Pipe;
    for cell in &mut n.cells {
        // (the cell the block begins in may begin above or before it)
        let (r, c) = (cell.row.max(r0), cell.col.max(c0));
        let covers = r < cell.row + cell.row_span && c < cell.col + cell.col_span;
        if covers && r < r0 + h && c < c0 + w {
            cell.text = pasted_text(cells[r - r0].get(c - c0).map_or("", String::as_str), pipe);
            cell.lines.clear();
            cell.align = Alignment::AlignDefault;
        }
    }
    Ok(n)
}

/// What a caption's text begins with: its `Table:` or `:` and the spaces
/// after it (`Table: ` where it has neither).
fn caption_marker(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let n = if lower.starts_with("table:") {
        6
    } else if s.starts_with(':') {
        1
    } else {
        return "Table: ".into();
    };
    let spaces = s[n..].len() - s[n..].trim_start_matches([' ', '\t']).len();
    format!(
        "{}{}",
        &s[..n],
        if spaces == 0 { " " } else { &s[n..n + spaces] }
    )
}

/// A caption as a page shows it: without its marker, on one line.
fn caption_text(t: &Table, c: &Caption) -> String {
    let marker = caption_marker(&c.text);
    let s = match c.text.starts_with(marker.trim_end()) {
        true => &c.text[marker.trim_end().len()..],
        false => c.text.as_str(),
    };
    let quote = t.prefix.trim_end();
    s.lines()
        .map(|l| l.trim().strip_prefix(quote).unwrap_or(l.trim()).trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Why a table cannot be a pipe table, in words for the person.
fn misfit_words(m: &Misfit) -> String {
    match m {
        Misfit::Merged { .. } => "merged cells".into(),
        Misfit::Lines { .. } => "a cell of more than one line".into(),
        Misfit::NotInline { row, col } => format!(
            "the cell in row {}, column {} (it is more than a line of text)",
            row + 1,
            col + 1
        ),
        Misfit::HeadRows(n) => format!("{n} head rows"),
        Misfit::Foot => "a foot".into(),
        Misfit::Bodies(n) => format!("{n} bodies"),
        Misfit::Attributes => "attributes of a row or a part".into(),
        Misfit::NoHead => "no head row".into(),
        _ => "something a pipe table cannot hold".into(),
    }
}

/// Text typed in a cell as the cell is given it: a tab is spaces (the grid
/// writer measures none).
fn typed_text(s: &str) -> String {
    s.replace('\t', "    ").replace('\r', "")
}

/// The words for a refusal of the model's.
fn why(e: &TableError, what: &str) -> String {
    match e {
        TableError::Crosses => format!(
            "A merged cell spans this {what} and the one beside it: they move together or not at all."
        ),
        TableError::Parts => format!("The {what} cannot leave the table’s head, body or foot."),
        TableError::Empty => format!("The table’s last {what} cannot be deleted."),
        TableError::OutOfRange => format!("There is no {what} there."),
        _ => format!("The table cannot be changed so at this {what}."),
    }
}

/// A place in a table: the cell (its index in `cells`), the line of the
/// cell's lines (from its first), the place in the cell's text (bytes),
/// and the row of the table whose lines it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    cell: usize,
    line: usize,
    offset: usize,
    row: usize,
    /// How far past its line's text (in the padding, spaces) the place is.
    beyond: usize,
}

/// A cell's text as its source has it: its lines in the text, joined by
/// line breaks. (The model's text is the reader's: tabs expanded, NFC;
/// this is what the person typed, which a cell keeps exactly; with a tab
/// in it, the reader's, since the grid writer measures no tab.)
fn source_text(text: &str, c: &Cell) -> String {
    let s: Vec<&str> = c.lines.iter().map(|r| &text[r.clone()]).collect();
    let s = s.join("\n");
    if s.contains('\t') || s.contains('\r') {
        return c.text.clone();
    }
    s
}

/// The table with each cell's text its source's.
fn sourced(text: &str, t: &Table) -> Table {
    let mut t = t.clone();
    if t.kind == TableKind::Grid {
        let texts: Vec<String> = t.cells.iter().map(|c| source_text(text, c)).collect();
        for (c, s) in t.cells.iter_mut().zip(texts) {
            c.text = s;
        }
    }
    t
}

/// Where the cells of a grid table are on its lines.
struct Layout {
    /// Each line of the table: where it begins (its left side, after a
    /// container's prefix) and ends (before its line ending), and the
    /// cells on it: each one's index, and its inside, from the byte after
    /// its left side to its right side.
    lines: Vec<LayoutLine>,
    /// Each row's first and last line (indices of `lines`).
    rows: Vec<(usize, usize)>,
}

struct LayoutLine {
    start: usize,
    end: usize,
    cells: Vec<(usize, usize, usize)>,
}

impl Layout {
    /// The layout of a grid table read from `text`.
    fn of(text: &str, t: &Table) -> Option<Layout> {
        let r = t.table_range.clone();
        let mut lines = Vec::new();
        let mut at = r.start;
        for piece in text[r.clone()].split('\n') {
            let end = at + piece.strip_suffix('\r').map_or(piece.len(), str::len);
            // (a container's prefix is spaces and `>`: the table's left
            // side is the line's first `|` or `+`)
            let start = at + text[at..end].find(['|', '+'])?;
            lines.push(LayoutLine {
                start,
                end,
                cells: Vec::new(),
            });
            at += piece.len() + 1;
        }
        let line_of = |b: usize| lines.partition_point(|l| l.start <= b).saturating_sub(1);
        let mut rows = Vec::new();
        for row in &t.rows {
            let rr = row.range.clone()?;
            rows.push((line_of(rr.start), line_of(rr.end.max(rr.start + 1) - 1)));
        }
        // the columns' edges, in characters from the left side
        let widths: Vec<usize> = t.columns.iter().map(|c| c.width).collect();
        let mut l = Layout { lines, rows };
        for i in 0..l.lines.len() {
            // the cells on this line, by column
            let mut on: Vec<usize> = (0..t.cells.len())
                .filter(|&k| {
                    let c = &t.cells[k];
                    let first = l.rows.get(c.row).map(|r| r.0);
                    let last = l.rows.get(c.row + c.row_span - 1).map(|r| r.1);
                    matches!((first, last), (Some(a), Some(b)) if a <= i && i <= b)
                })
                .collect();
            on.sort_by_key(|&k| t.cells[k].col);
            let line = &l.lines[i];
            let bytes = text.as_bytes();
            let mut pos = line.start;
            let mut col = 0;
            let mut boxes = Vec::new();
            let mut next = on.iter().peekable();
            while col < widths.len() {
                match next.peek() {
                    Some(&&k) if t.cells[k].col == col => {
                        next.next();
                        let c = &t.cells[k];
                        let inside = pos + 1;
                        let first = l.rows[c.row].0;
                        let after = match c.lines.get(i - first) {
                            Some(s) if s.end >= inside => s.end,
                            _ => inside,
                        };
                        let mut side = after;
                        while side < line.end && bytes[side] == b' ' {
                            side += 1;
                        }
                        if side >= line.end {
                            return None;
                        }
                        boxes.push((k, inside, side));
                        pos = side;
                        col += c.col_span;
                    }
                    _ => {
                        // a stretch of border: characters of one byte
                        pos += widths[col] + 1;
                        col += 1;
                        if pos > line.end {
                            return None;
                        }
                    }
                }
            }
            l.lines[i].cells = boxes;
        }
        Some(l)
    }

    /// The table's line a byte is on.
    fn line_at(&self, b: usize) -> Option<usize> {
        let i = self
            .lines
            .partition_point(|l| l.start <= b)
            .checked_sub(1)?;
        (b <= self.lines[i].end).then_some(i)
    }

    /// The cell at byte `b` and the place in its text: inside a cell's
    /// sides (just before its right side counts as inside).
    fn place(&self, t: &Table, b: usize) -> Option<Place> {
        let i = self.line_at(b)?;
        let &(k, inside, _) = self.lines[i]
            .cells
            .iter()
            .find(|&&(_, a, s)| a <= b && b <= s)?;
        let c = &t.cells[k];
        let line = i - self.rows[c.row].0;
        let end = match c.lines.get(line) {
            Some(r) if !r.is_empty() => r.end,
            _ => inside + 1,
        };
        let row = (c.row..c.row + c.row_span)
            .rev()
            .find(|&r| self.rows[r].0 <= i)
            .unwrap_or(c.row);
        Some(Place {
            cell: k,
            line,
            offset: self.offset(t, k, line, b),
            row,
            beyond: b.saturating_sub(end),
        })
    }

    /// The place in cell `k`'s text (its source's) of byte `b` on its
    /// line `line`: in its padding, the end of that line's text; before
    /// it, its start; past the text's lines, the text's end.
    fn offset(&self, t: &Table, k: usize, line: usize, b: usize) -> usize {
        let c = &t.cells[k];
        let mut off = 0;
        for (j, r) in c.lines.iter().enumerate() {
            if j == line {
                return off + b.clamp(r.start, r.end) - r.start;
            }
            off += r.len() + 1;
        }
        off.saturating_sub(1)
    }

    /// Where the text of line `j` of cell `k` begins: its first character,
    /// or after the space after the left side where it has none.
    fn line_start(&self, t: &Table, k: usize, j: usize) -> Option<usize> {
        let c = &t.cells[k];
        let i = self.rows[c.row].0 + j;
        let &(_, inside, side) = self.lines.get(i)?.cells.iter().find(|x| x.0 == k)?;
        Some(match c.lines.get(j) {
            Some(r) if !r.is_empty() || r.start > inside => r.start,
            _ => (inside + 1).min(side),
        })
    }

    /// The cell's text, and the places in it that `from..to` of the text
    /// (on one line, in cell `k`, the cursor at `at`) replace. A deletion
    /// of what is not the cell's text (its padding, the space after its
    /// left side, a side) joins the line with the cell's line before it
    /// (the cursor at the deletion's end, at the line's start: Backspace)
    /// or after it (the cursor at its start, after the line's text:
    /// Delete), or deletes nothing.
    fn replacing(
        &self,
        t: &Table,
        text: &str,
        (from, to, at): (usize, usize, usize),
        k: usize,
    ) -> Result<(String, usize, usize), Refused> {
        let crosses = || Refused::new("A change across cells is not made in a table.");
        let s = source_text(text, &t.cells[k]);
        if self.line_at(from) != self.line_at(to) {
            return Err(crosses());
        }
        let a = self.place(t, from).filter(|p| p.cell == k);
        let b = self.place(t, to).filter(|p| p.cell == k);
        let deletion = from < to;
        let beyond = a.map_or(0, |a| a.beyond);
        let (x, y, line) = match (a, b) {
            (Some(a), Some(b)) => (a.offset, b.offset, a.line),
            // the left side deleted (Backspace just inside it), or the
            // right side (Delete just inside it)
            (None, Some(b)) if deletion && at == to && to - from == 1 => {
                (b.offset, b.offset, b.line)
            }
            (Some(a), None) if deletion && at == from && to - from == 1 => {
                (a.offset, a.offset, a.line)
            }
            _ => return Err(crosses()),
        };
        // typed on a blank line past the text's last: line breaks to it;
        // typed in the padding past a line's text: the spaces to it (what
        // is typed goes where the cursor is)
        let lines = s.split('\n').count();
        let spaces = " ".repeat(beyond);
        if !deletion && line >= lines {
            let mut s = s;
            s.push_str(&"\n".repeat(line + 1 - lines));
            s.push_str(&spaces);
            let end = s.len();
            return Ok((s, end, end));
        }
        if !deletion && x == y && beyond > 0 {
            let mut s = s;
            s.insert_str(x, &spaces);
            return Ok((s, x + beyond, x + beyond));
        }
        if x < y || !deletion {
            return Ok((s, x, y));
        }
        let start = line_offset(&s, line);
        let end = start + s[start..].find('\n').unwrap_or(s.len() - start);
        if at == to && x == start && start > 0 {
            // Backspace at a line's start: the line break before it
            return Ok((s, start - 1, start));
        }
        if at == from && x == end && end < s.len() {
            // Delete at a line's end: the line break after it
            return Ok((s, end, end + 1));
        }
        Ok((s, x, x))
    }
}

/// Where line `j` of a text begins.
fn line_offset(s: &str, j: usize) -> usize {
    let mut off = 0;
    for (n, l) in s.split('\n').enumerate() {
        if n == j {
            return off;
        }
        off += l.len() + 1;
    }
    s.len()
}

/// The place in a pipe table: the cell whose text a byte is in or nearest
/// before (pipe tables have only `to-grid`).
fn pipe_place(text: &str, t: &Table, b: usize) -> Place {
    let _ = text;
    let mut best = 0;
    for (k, c) in t.cells.iter().enumerate() {
        if let Some(r) = c.lines.first()
            && r.start <= b + 1
        {
            best = k;
        }
    }
    let c = &t.cells[best];
    let offset = c
        .lines
        .first()
        .map_or(0, |r| b.clamp(r.start, r.end) - r.start);
    Place {
        cell: best,
        line: 0,
        offset,
        row: c.row,
        beyond: 0,
    }
}

/// The cursor in cell `k` of the table as it is (no edit): at `offset` of
/// its text, or at its end.
fn cursor_at(
    text: &str,
    t: &Table,
    layout: Option<&Layout>,
    k: usize,
    offset: Option<usize>,
    cell: [usize; 2],
) -> Done {
    let at = layout.and_then(|l| place_in(text, t, l, k, offset, None));
    Done {
        cursor: at.map(|a| [a, a]),
        cell: Some(cell),
        ..Done::default()
    }
}

/// The byte of `offset` in cell `k`'s text (its end, by default).
fn place_in(
    text: &str,
    t: &Table,
    l: &Layout,
    k: usize,
    offset: Option<usize>,
    intended: Option<&str>,
) -> Option<usize> {
    let s = intended.map_or_else(|| source_text(text, &t.cells[k]), str::to_owned);
    let off = offset.unwrap_or(s.len()).min(s.len());
    // the line of the text, and the place in it
    let mut j = 0;
    let mut start = 0;
    for (n, line) in s.split('\n').enumerate() {
        if off <= start + line.len() {
            j = n;
            break;
        }
        start += line.len() + 1;
        j = n + 1;
    }
    let base = l.line_start(t, k, j)?;
    let i = l.rows[t.cells[k].row].0 + j;
    let side = l.lines[i].cells.iter().find(|x| x.0 == k)?.2;
    Some((base + off - start).min(side))
}

/// What [`write`] is asked besides the table: the cursor's cell
/// (row, column) and its place in the cell's text (`None`: the text's
/// end), the text the cell was given (where that place is counted), the
/// caption the table must read back with, and the request's flags.
struct Want<'a> {
    target: (usize, usize),
    offset: Option<usize>,
    intended: Option<&'a str>,
    caption: Option<&'a str>,
    flags: Flags,
    /// The table read back must have the very cells written.
    exact: bool,
}

/// The edit that writes `new` where `old` is in `text`, with the cursor
/// in the cell asked for: as a pipe table where `old` was one, the request
/// keeps pipe tables, and `new` fits one; else as a grid table.
fn write(
    text: &str,
    old: &Table,
    new: &Table,
    opts: &Options,
    want: &Want,
) -> Result<Done, Refused> {
    let range = old.range.clone();
    let splice =
        |written: &str| format!("{}{}{}", &text[..range.start], written, &text[range.end..]);
    let keep = want.flags.keep_pipe && old.kind == TableKind::Pipe;
    // (why it is not a pipe table any more, when it was one)
    let mut why: Option<String> = None;
    let mut out: Option<(String, String, Table)> = None;
    if keep {
        match new.pipe_misfit() {
            Some(m) => why = Some(misfit_words(&m)),
            // (a pipe table's cells made blocks: `merge` of one cell)
            None if new.kind == TableKind::Grid => why = Some("merged cells".into()),
            None => {
                // (written, it must read back as the same cells: a `|` in a
                // cell's text would make two)
                let pipe = new.to_pipe().ok().and_then(|w| {
                    let after = splice(&w);
                    let t2 = table::table_at(&after, range.start, opts)?;
                    (t2.kind == TableKind::Pipe && same_cells(new, &t2)).then_some((w, after, t2))
                });
                match pipe {
                    Some(p) => out = Some(p),
                    None => why = Some("what this change made of a cell (a | in its text?)".into()),
                }
            }
        }
    }
    let (written, after, t2) = match out {
        Some(p) => p,
        None => {
            let written = new.to_grid();
            let after = splice(&written);
            // read again: the cursor's place, and a check that it is a table
            let Some(t2) = table::table_at(&after, range.start, opts) else {
                return refuse(
                    "The table could not be written so that it reads back: nothing was changed.",
                );
            };
            // (values pasted must read back as the cells they were given
            // to: one that drew a border would not)
            if want.exact && !same_cells(&new.as_grid(), &t2) {
                return refuse(
                    "What was pasted cannot be written in this table so that it reads back: nothing was pasted.",
                );
            }
            (written, after, t2)
        }
    };
    if let Some(c) = want.caption
        && t2
            .caption
            .as_ref()
            .map(|x| caption_text(&t2, x))
            .unwrap_or_default()
            != c
    {
        return refuse(
            "The caption would not be read as the table’s caption: nothing was changed.",
        );
    }
    let target = want.target;
    let k = t2
        .cell_covering(
            target.0.min(t2.rows.len() - 1),
            target.1.min(t2.columns.len() - 1),
        )
        .unwrap_or(0);
    let cursor = match t2.kind {
        TableKind::Grid => Layout::of(&after, &t2)
            .and_then(|l| place_in(&after, &t2, &l, k, want.offset, want.intended)),
        TableKind::Pipe => pipe_cursor(&after, &t2, k),
    }
    .unwrap_or(range.start);
    // the edit, as small as it can be: what differs between the old text
    // of the table and the new
    let old_s = &text[range.clone()];
    let (p, s) = common(old_s, &written);
    let edit = (
        range.start + p..range.end - s,
        written[p..written.len() - s].to_owned(),
    );
    let c = &t2.cells[k];
    let became = keep && t2.kind == TableKind::Grid;
    Ok(Done {
        edit: Some(edit),
        cursor: Some([cursor, cursor]),
        cell: Some([c.row, c.col]),
        table: want.flags.read_after.then(|| model(&after, &t2)),
        cell_lines: match want.flags.read_after {
            true => lines_of(&after, &t2, k),
            false => Vec::new(),
        },
        became_grid: became.then(|| why.unwrap_or_else(|| "what this change made".into())),
        misfits: match became {
            true => old
                .grid_misfits()
                .into_iter()
                .map(|(r, c)| [r, c])
                .collect(),
            false => Vec::new(),
        },
    })
}

/// Whether a table written and read again has the cells it was written
/// from (their places, spans and texts, the spaces around a text aside).
fn same_cells(a: &Table, b: &Table) -> bool {
    a.columns.len() == b.columns.len()
        && a.cells.len() == b.cells.len()
        && a.cells.iter().zip(&b.cells).all(|(x, y)| {
            (x.row, x.col, x.row_span, x.col_span) == (y.row, y.col, y.row_span, y.col_span)
                && x.text.trim() == y.text.trim()
        })
}

/// Where cell `k`'s lines are in `text`, when its text as a page gets it
/// ([`model`]) is exactly theirs joined by line breaks; else none.
fn lines_of(text: &str, t: &Table, k: usize) -> Vec<Range<usize>> {
    let c = &t.cells[k];
    let shown = match t.kind {
        TableKind::Grid => source_text(text, c),
        TableKind::Pipe => c.text.clone(),
    };
    let joined: Vec<&str> = c.lines.iter().map(|r| &text[r.clone()]).collect();
    match joined.join("\n") == shown {
        true => c.lines.clone(),
        false => Vec::new(),
    }
}

/// The end of cell `k`'s text: where the table editor leaves the cursor.
fn cell_end(text: &str, t: &Table, layout: Option<&Layout>, k: usize) -> Option<usize> {
    match t.kind {
        TableKind::Grid => place_in(text, t, layout?, k, None, None),
        TableKind::Pipe => pipe_cursor(text, t, k),
    }
}

/// The end of a pipe table's cell's text; for an empty cell, after the
/// space after the `|` before it (its row's text read for its pipes).
fn pipe_cursor(text: &str, t: &Table, k: usize) -> Option<usize> {
    let c = &t.cells[k];
    if let Some(r) = c.lines.first() {
        return Some(r.end);
    }
    let rr = t.rows.get(c.row)?.range.clone()?;
    let row = &text[rr.clone()];
    // the row's unescaped pipes
    let mut pipes = Vec::new();
    let mut escaped = false;
    for (i, b) in row.bytes().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match b {
            b'\\' => escaped = true,
            b'|' => pipes.push(i),
            _ => {}
        }
    }
    let leading = row.trim_start().starts_with('|');
    let before = match (leading, c.col) {
        (true, n) => pipes.get(n).copied(),
        (false, 0) => return Some(rr.start),
        (false, n) => pipes.get(n - 1).copied(),
    }?;
    let after = before + 1 + usize::from(row[before + 1..].starts_with(' '));
    Some(rr.start + after.min(row.len()))
}

/// The lengths of the common start and end of two texts (on character
/// boundaries, not overlapping), the end taken first and never the whole
/// of `a`: an edit of a table then begins and ends inside it (its first
/// and last characters, a border's `+`, stay), and a page's span of the
/// table, moved through the edit, holds what it adds at either end (a
/// row after the last).
fn common(a: &str, b: &str) -> (usize, usize) {
    let most = a.len().min(b.len()).min(a.len().saturating_sub(1));
    let mut s = a
        .bytes()
        .rev()
        .zip(b.bytes().rev())
        .take(most)
        .take_while(|(x, y)| x == y)
        .count();
    while !a.is_char_boundary(a.len() - s) || !b.is_char_boundary(b.len() - s) {
        s -= 1;
    }
    let most = a.len().min(b.len()) - s;
    let mut p = a
        .bytes()
        .zip(b.bytes())
        .take(most)
        .take_while(|(x, y)| x == y)
        .count();
    while !a.is_char_boundary(p) || !b.is_char_boundary(p) {
        p -= 1;
    }
    (p, s)
}

/// The table as a page gets it.
fn model(text: &str, t: &Table) -> Model {
    let kind = |k: PartKind| match k {
        PartKind::Head => "head",
        PartKind::Body => "body",
        PartKind::Foot => "foot",
    };
    Model {
        kind: match t.kind {
            TableKind::Grid => "grid",
            TableKind::Pipe => "pipe",
        }
        .into(),
        columns: t
            .columns
            .iter()
            .map(|c| ModelColumn {
                align: Align::of(c.align),
                width: c.width,
            })
            .collect(),
        parts: t
            .parts
            .iter()
            .map(|p| ModelPart {
                kind: kind(p.kind).into(),
                rows: p.rows,
            })
            .collect(),
        rows: t.rows.len(),
        cells: t
            .cells
            .iter()
            .map(|c| ModelCell {
                row: c.row,
                col: c.col,
                rows: c.row_span,
                cols: c.col_span,
                text: match t.kind {
                    TableKind::Grid => source_text(text, c),
                    TableKind::Pipe => c.text.clone(),
                },
            })
            .collect(),
        from: units_of(text, t.range.start),
        to: units_of(text, t.range.end),
        caption: t.caption.as_ref().map(|c| ModelCaption {
            text: caption_text(t, c),
            before: c.before,
        }),
        window: None,
    }
}

/// The text of a new table (two columns, a head row and a body row).
const NEW: &str = "+-----+-----+\n|     |     |\n+=====+=====+\n|     |     |\n+-----+-----+";

/// Whether a line is blank (a line of a container's prefix only, spaces
/// and `>`, is).
fn is_blank(l: &str) -> bool {
    l.trim().trim_start_matches('>').trim().is_empty()
}

/// The end of the block whose line ends at `le` (the cursor's line, not
/// blank, at `at`): its last line's end, where a new table goes after it.
/// A leaf block that pandadown marks (a heading, a line block…) ends where
/// its span does; a paragraph, which it does not mark, goes on down to a
/// blank line or a line where another block begins (an item, a quote, a
/// fenced div's fence…), so lazy lines are the paragraph's. Code (a code
/// block, raw HTML or a raw block, the metadata) is refused: a table there
/// would be text.
fn block_end(text: &str, opts: &Options, at: usize, le: usize) -> Result<usize, Refused> {
    use pandadown::SpanKind as K;
    let spans = pandadown::source_spans(text, opts);
    let line_end = |b: usize| text[b..].find('\n').map_or(text.len(), |i| b + i);
    for s in &spans {
        let r = &s.range;
        match s.kind {
            K::CodeBlock | K::RawBlock | K::HtmlBlock | K::MetadataBlock | K::TitleBlock
                if r.start <= at && at < r.end =>
            {
                return refuse(
                    "A table cannot be made in code (a code block, raw HTML, the metadata): put the cursor outside it.",
                );
            }
            K::Heading(_)
            | K::ThematicBreak
            | K::LinkDefinition
            | K::LineBlock
            | K::DefinitionTerm
                if r.start <= at && at <= r.end && r.end > r.start =>
            {
                return Ok(line_end(r.end - 1).max(le));
            }
            _ => {}
        }
    }
    // where a block begins: the lines after the cursor's that end the
    // paragraph
    let begins = |from: usize, to: usize| {
        spans.iter().any(|s| {
            !s.continued
                && from <= s.range.start
                && s.range.start < to.max(from + 1)
                && matches!(
                    s.kind,
                    K::Heading(_)
                        | K::ThematicBreak
                        | K::CodeBlock
                        | K::RawBlock
                        | K::HtmlBlock
                        | K::BlockQuote
                        | K::ListItem
                        | K::Div
                        | K::DivMarker
                        | K::FootnoteDefinition
                        | K::LinkDefinition
                        | K::Table
                        | K::DefinitionTerm
                        | K::Definition
                        | K::LineBlock
                )
        })
    };
    let mut end = le;
    while end < text.len() {
        let next = end + 1;
        let next_end = line_end(next);
        if is_blank(&text[next..next_end]) || begins(next, next_end) {
            break;
        }
        end = next_end;
    }
    Ok(end)
}

/// A new table at byte `at`: on its own lines after the block the cursor
/// is in (on the cursor's line when it is blank), a blank line before and
/// after it where the text around is not blank; the later lines begin as
/// the cursor's line does (a list item's indentation, a quote's `>`).
fn new_table(text: &str, opts: &Options, at: usize) -> Result<Done, Refused> {
    if table::table_at(text, at, opts).is_some() {
        return refuse("The cursor is in a table already.");
    }
    let ls = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let le = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let line = &text[ls..le];
    let blank = is_blank(line);
    // (the block's end; also refuses in code, a blank line of it too)
    let end = block_end(text, opts, at, le)?;
    let le = if blank { le } else { end };
    // the prefix: a quote's markers and the indentation, a list item's
    // marker as spaces
    let lead: String = {
        let mut p = String::new();
        let mut rest = line;
        loop {
            let t = rest.trim_start_matches(' ');
            p.push_str(&rest[..rest.len() - t.len()]);
            rest = t;
            if let Some(r) = rest.strip_prefix('>') {
                p.push('>');
                rest = r;
                continue;
            }
            break;
        }
        // a list item's marker: its width in spaces
        let m = rest.find(|c: char| !(c.is_ascii_digit())).unwrap_or(0);
        let marker = if rest.starts_with(['-', '*', '+']) && rest[1..].starts_with(' ') {
            Some(1)
        } else if m > 0 && rest[m..].starts_with(['.', ')']) && rest[m + 1..].starts_with(' ') {
            Some(m + 1)
        } else {
            None
        };
        if let Some(w) = marker {
            let spaces = rest[w..].len() - rest[w..].trim_start_matches(' ').len();
            p.push_str(&" ".repeat(w + spaces.clamp(1, 4)));
        }
        p
    };
    let prev_blank = ls == 0 || is_blank(text[..ls - 1].rsplit('\n').next().unwrap_or(""));
    let next = (le < text.len()).then(|| text[le + 1..].split('\n').next().unwrap_or(""));
    let next_blank = next.is_none_or(is_blank);
    // on a blank line, the table is that line (after its prefix); else
    // after the cursor's block; a blank line before and after it
    let (from, to, before) = match blank {
        true => {
            let from = ls + lead.len().min(line.len());
            let gap = if prev_blank {
                String::new()
            } else {
                format!("\n{lead}")
            };
            (from, le, gap)
        }
        false => (le, le, format!("\n{lead}\n{lead}")),
    };
    let body = NEW.replace('\n', &format!("\n{lead}"));
    let after = if next_blank {
        String::new()
    } else {
        format!("\n{lead}")
    };
    let insert = format!("{before}{body}{after}");
    let new_text = format!("{}{}{}", &text[..from], insert, &text[to..]);
    let start = from + before.len();
    // the cursor in the first cell: after "+-----+-----+\n" and the
    // prefix, `| `
    let first = start + NEW.find('\n').unwrap_or(0) + 1 + lead.len() + 2;
    if table::table_at(&new_text, first, opts).is_none() {
        return refuse("A table cannot be made here.");
    }
    Ok(Done {
        edit: Some((from..to, insert)),
        cursor: Some([first, first]),
        cell: Some([0, 0]),
        ..Done::default()
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod common_tests {
    #[test]
    fn an_edit_begins_and_ends_inside_the_table() {
        // a row added after the last: not at the old text's end
        let (p, s) = super::common("+-+\n|a|\n+-+", "+-+\n|a|\n+-+\n| |\n+-+");
        assert!(p >= 1 && s >= 1, "{p} {s}");
        assert_eq!(super::common("abc", "abc"), (1, 2));
        assert_eq!(super::common("a中", "a中b"), (4, 0));
        assert_eq!(super::common("", "x"), (0, 0));
    }
}
