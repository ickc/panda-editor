//! Tables in the text (DESIGN.md, "Tables in the text"): the operations
//! that the editor's helpers in a grid table ask for, done on pandadown's
//! table model (`pandadown::table`), and the edit each makes of the text.
//!
//! A request names a place in the text (`at`, where the cursor is) and an
//! [`Op`]; the answer is an [`Edit`]: one range of the text and what
//! replaces it, and where the cursor goes. Nothing here changes a
//! document: the page applies the edit as one transaction of its own (one
//! step of undo) and pushes it as any typing. The same requests serve the
//! table editor to come: [`Op::Read`] gives the table as cells, and an
//! operation can name its cell by row and column instead of by the cursor.
//!
//! Places are bytes of the text here; [`answer`] takes and gives UTF-16
//! code units, as the protocol does.

use std::ops::Range;

use pandadown::Options;
use pandadown::panir::Alignment;
use pandadown::table::{self, Cell, PartKind, Table, TableError, TableKind};
use serde::{Deserialize, Serialize};

use crate::render::Extensions;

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
}

/// A request: the place, the cell (by its row and column, for a page
/// that knows it; else the one at `at`), and the operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub at: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<[usize; 2]>,
    pub op: Op,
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
    /// Why it cannot be a pipe table, if it cannot (plain words).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub misfit: Option<String>,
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
}

/// Why nothing was done, in words for the person (the status line).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused(pub String);

fn refuse<T>(why: &str) -> Result<T, Refused> {
    Err(Refused(why.to_owned()))
}

/// [`apply`] with the protocol's places (UTF-16 code units).
pub fn answer(text: &str, ext: Extensions, req: &Request) -> Result<Answer, Refused> {
    let byte =
        |u: u32| byte_of(text, u).ok_or_else(|| Refused("That place is not in the text.".into()));
    let at = byte(req.at)?;
    let op = match &req.op {
        Op::Replace {
            from, to, text: t, ..
        } => ByteOp::Replace(byte(*from)?, byte(*to)?, t.clone()),
        op => ByteOp::Other(op.clone()),
    };
    let done = apply(text, ext, at, req.cell, &op)?;
    let mut out = Answer {
        edit: None,
        cursor: None,
        cell: done.cell,
        table: done.table,
    };
    if let Some((range, insert)) = done.edit {
        let after = format!("{}{}{}", &text[..range.start], insert, &text[range.end..]);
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
            .ok_or_else(|| Refused("There is no table here that can be read as cells.".into()));
    };
    if let ByteOp::Other(Op::Read) = op {
        let place = Layout::of(text, &t).and_then(|l| l.place(&t, at));
        return Ok(Done {
            table: Some(model(text, &t)),
            cell: cell.or(place.map(|p| [t.cells[p.cell].row, t.cells[p.cell].col])),
            cursor: Some([at, at]),
            edit: None,
        });
    }
    let to_grid = matches!(op, ByteOp::Other(Op::ToGrid));
    if t.kind == TableKind::Pipe && !to_grid {
        return refuse(
            "This is a pipe table: the table's commands work in grid tables (convert it first).",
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
            None => return plain().ok_or_else(|| Refused("The cursor is not in a cell.".into())),
        },
        (None, None) => pipe_place(text, &t, at),
    };
    let (r0, c0) = (t.cells[place.cell].row, t.cells[place.cell].col);
    let (rs, cs) = (t.cells[place.cell].row_span, t.cells[place.cell].col_span);
    let nrows = t.rows.len();
    let ncols = t.columns.len();
    let base = sourced(text, &t);
    let model_err = |e: TableError, what: &str| Refused(why(&e, what));
    // the new table, and the cursor: a cell (row, column) and a place in
    // its text (`None`: the text's end)
    // (the text the cell is given, where the cursor's place is counted in
    // it: the reader would leave out a blank line typed at its end)
    let mut intended: Option<String> = None;
    let (new, target, offset): (Table, (usize, usize), Option<usize>) = match op {
        ByteOp::Replace(from, to, insert) => {
            let Some(l) = &layout else {
                return refuse("This table's lines cannot be followed.");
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
        },
    };
    let _ = cs;
    write(text, &t, &new, &opts, target, offset, intended.as_deref())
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
        TableError::Parts => format!("The {what} cannot leave the table's head, body or foot."),
        TableError::Empty => format!("The table's last {what} cannot be deleted."),
        TableError::OutOfRange => format!("There is no {what} there."),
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
        let crosses = || Refused("A change across cells is not made in a table.".into());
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

/// The edit that writes `new` where `old` is in `text`, with the cursor
/// in cell `target` at `offset` of its text (its end by default).
fn write(
    text: &str,
    old: &Table,
    new: &Table,
    opts: &Options,
    target: (usize, usize),
    offset: Option<usize>,
    intended: Option<&str>,
) -> Result<Done, Refused> {
    let written = new.to_grid();
    let range = old.range.clone();
    let after = format!("{}{}{}", &text[..range.start], written, &text[range.end..]);
    // read again: the cursor's place, and a check that it is a table
    let Some(t2) = table::table_at(&after, range.start, opts) else {
        return refuse(
            "The table could not be written so that it reads back: nothing was changed.",
        );
    };
    let k = t2
        .cell_covering(
            target.0.min(t2.rows.len() - 1),
            target.1.min(t2.columns.len() - 1),
        )
        .unwrap_or(0);
    let cursor = Layout::of(&after, &t2)
        .and_then(|l| place_in(&after, &t2, &l, k, offset, intended))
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
    Ok(Done {
        edit: Some(edit),
        cursor: Some([cursor, cursor]),
        cell: Some([c.row, c.col]),
        table: None,
    })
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
        misfit: t.pipe_misfit().map(|m| format!("{m:?}")),
    }
}

/// The text of a new table (two columns, a head row and a body row).
const NEW: &str = "+-----+-----+\n|     |     |\n+=====+=====+\n|     |     |\n+-----+-----+";

/// A new table at byte `at`: on its own lines, a blank line before and
/// after it where the text around is not blank; the later lines begin as
/// the cursor's line does (a list item's indentation, a quote's `>`).
fn new_table(text: &str, opts: &Options, at: usize) -> Result<Done, Refused> {
    if table::table_at(text, at, opts).is_some() {
        return refuse("The cursor is in a table already.");
    }
    let ls = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let le = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let line = &text[ls..le];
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
        let m = rest.find(|c: char| !(c.is_ascii_digit())).map_or(0, |i| i);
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
    // (a line of the prefix only is blank)
    let is_blank = |l: &str| l.trim().trim_start_matches('>').trim().is_empty();
    let blank = is_blank(line);
    let prev_blank = ls == 0 || is_blank(text[..ls - 1].rsplit('\n').next().unwrap_or(""));
    let next = (le < text.len()).then(|| text[le + 1..].split('\n').next().unwrap_or(""));
    let next_blank = next.is_none_or(is_blank);
    // on a blank line, the table is that line (after its prefix); else
    // after the cursor's line; a blank line before and after it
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
        table: None,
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
