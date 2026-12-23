//! The whole-table reading and writing that the windowed one replaced
//! (DESIGN, "A windowed grid"): kept as the tests' reference, which the
//! windowed answers must equal on every table under the old bound.

use super::*;
use crate::table::{Align, ModelCell, ModelColumn, ModelPart};

pub const MAX_ROWS: usize = 5_000;
pub const MAX_CELLS: usize = 10_000;

/// The text of rows of fields' texts.
fn join(rows: &[Vec<String>], d: Delimiter, trailing: bool) -> String {
    let mut out = String::new();
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        for (j, f) in r.iter().enumerate() {
            if j > 0 {
                out.push(if d == Delimiter::Tab { '\t' } else { ',' });
            }
            out.push_str(f);
        }
    }
    // (a last row that is one empty field needs its line break, or it is
    // not read back)
    let last_empty = rows.last().is_some_and(|r| r.len() == 1 && r[0].is_empty());
    if !rows.is_empty() && (trailing || last_empty) {
        out.push('\n');
    }
    out
}

/// What an operation did: the text after it, and the cell selected then.
pub struct Done {
    pub text: String,
    pub cell: [usize; 2],
}

fn refuse<T>(why: &str) -> Result<T, Refused> {
    Err(Refused::new(why.to_owned()))
}

/// Refuses a file too large for the grid, in the words the page shows.
fn check_size(rows: usize, cols: usize) -> Result<(), Refused> {
    let cells = rows.saturating_mul(cols);
    if rows > MAX_ROWS || cells > MAX_CELLS {
        return Err(Refused::too_large(format!(
            "This file is too large for the table ({rows} rows, {cells} cells; the table shows up to {MAX_ROWS} rows and {MAX_CELLS} cells): it is shown as text."
        )));
    }
    Ok(())
}

/// Does `op` on `cell` of `text`.
pub fn operate(
    text: &str,
    s: &Sheet,
    d: Delimiter,
    cell: [usize; 2],
    op: &Op,
) -> Result<Done, Refused> {
    let mut rows: Vec<Vec<String>> = s
        .rows
        .iter()
        .map(|r| {
            r.fields
                .iter()
                .map(|f| text[f.raw.clone()].to_string())
                .collect()
        })
        .collect();
    let ncols = s.columns();
    let nrows = rows.len().max(1);
    let [r, c] = cell;
    if r >= nrows || c >= ncols {
        return refuse("That cell is not in the table.");
    }
    let empty_row = || vec![String::new(); ncols];
    let cell = match op {
        Op::SetText { text: value } => {
            let field = encode(value, d)?;
            if rows.is_empty() {
                if value.is_empty() {
                    return Ok(Done {
                        text: text.to_string(),
                        cell,
                    });
                }
                rows.push(vec![String::new()]);
            }
            let row = &mut rows[r];
            if c >= row.len() {
                // (a cell beyond the row's end: padded only when it is set)
                if value.is_empty() {
                    return Ok(Done {
                        text: text.to_string(),
                        cell,
                    });
                }
                row.resize(c + 1, String::new());
            }
            // (the same value: the field keeps its own quoting)
            let had = s.rows.get(r).is_some_and(|x| x.fields.len() > c);
            let same = s.value(r, c) == value.replace("\r\n", "\n").replace('\r', "\n");
            if !(had && same) {
                row[c] = field;
            }
            [r, c]
        }
        Op::InsertRow { below } => {
            if rows.is_empty() {
                rows.push(vec![String::new()]);
            }
            let at = if *below { r + 1 } else { r };
            rows.insert(at, empty_row());
            [at, c]
        }
        Op::DeleteRow => {
            if nrows <= 1 {
                return refuse("The table’s only row cannot be deleted.");
            }
            rows.remove(r);
            [r.min(rows.len() - 1), c]
        }
        Op::MoveRow { down } => {
            let other = if *down { r + 1 } else { r.wrapping_sub(1) };
            if other >= rows.len() || r >= rows.len() {
                return refuse(if *down {
                    "The last row cannot move down."
                } else {
                    "The first row cannot move up."
                });
            }
            rows.swap(r, other);
            [other, c]
        }
        Op::InsertColumn { right } => {
            let k = if *right { c + 1 } else { c };
            for row in &mut rows {
                // (a row is changed only where it has a field to move
                // aside; a new last column is added to the full rows)
                if row.len() > k || (k == ncols && row.len() == ncols) {
                    row.insert(k, String::new());
                }
            }
            [r, k]
        }
        Op::DeleteColumn => {
            if ncols <= 1 {
                return refuse("The table’s only column cannot be deleted.");
            }
            for row in &mut rows {
                if row.len() > c {
                    row.remove(c);
                    if row.is_empty() {
                        row.push(String::new());
                    }
                }
            }
            [r, c.min(ncols - 2)]
        }
        Op::MoveColumn { right } => {
            let other = if *right { c + 1 } else { c.wrapping_sub(1) };
            if other >= ncols {
                return refuse(if *right {
                    "The last column cannot move right."
                } else {
                    "The first column cannot move left."
                });
            }
            let (a, b) = (c.min(other), c.max(other));
            for row in &mut rows {
                if row.len() > b {
                    row.swap(a, b);
                } else if row.len() == b && !row[a].is_empty() {
                    // (the field moves beyond the row's end: padded)
                    let f = std::mem::take(&mut row[a]);
                    row.push(f);
                }
            }
            [r, other]
        }
        Op::Merge { .. } | Op::Split => {
            return refuse("A CSV file has no merged cells.");
        }
        Op::Align { .. } | Op::Realign => {
            return refuse("A CSV file has no alignment.");
        }
        Op::Caption { .. } => return refuse("A CSV file has no caption."),
        Op::Part { .. } => {
            return refuse(
                "A CSV file’s first row is its head, as pandoc reads it: the parts cannot be chosen.",
            );
        }
        _ => return refuse("That is not done in a CSV file."),
    };
    Ok(Done {
        text: join(&rows, d, s.trailing),
        cell,
    })
}

/// The table as a page gets it: every cell of one row and column, the
/// missing ones of a short row empty; the first row the head. Refused
/// above the bound, before a cell is made.
pub fn model(text: &str, s: &Sheet) -> Result<Model, Refused> {
    let nrows = s.rows.len().max(1);
    let ncols = s.columns();
    check_size(nrows, ncols)?;
    let mut cells = Vec::with_capacity(nrows * ncols);
    for row in 0..nrows {
        for col in 0..ncols {
            cells.push(ModelCell {
                row,
                col,
                rows: 1,
                cols: 1,
                text: s.value(row, col).to_string(),
            });
        }
    }
    let mut parts = vec![ModelPart {
        kind: "head".into(),
        rows: 1,
    }];
    if nrows > 1 {
        parts.push(ModelPart {
            kind: "body".into(),
            rows: nrows - 1,
        });
    }
    Ok(Model {
        kind: "csv".into(),
        columns: vec![
            ModelColumn {
                align: Align::Default,
                width: 0,
            };
            ncols
        ],
        parts,
        rows: nrows,
        cells,
        from: 0,
        to: units_of(text, text.len()),
        caption: None,
        window: None,
    })
}

/// The cell that holds byte `at`.
pub fn cell_at(s: &Sheet, at: usize) -> [usize; 2] {
    for (r, row) in s.rows.iter().enumerate() {
        if at <= row.range.end {
            if at < row.range.start {
                return [r, 0];
            }
            let c = row
                .fields
                .iter()
                .position(|f| at <= f.raw.end)
                .unwrap_or(row.fields.len() - 1);
            return [r, c];
        }
    }
    [s.rows.len().saturating_sub(1), 0]
}

/// Where a cell's text ends in the text (its row's end beyond it).
pub fn cell_end(s: &Sheet, [r, c]: [usize; 2]) -> usize {
    match s.rows.get(r) {
        Some(row) => row.fields.get(c).map_or(row.range.end, |f| f.raw.end),
        None => s.rows.last().map_or(0, |row| row.range.end),
    }
}

/// The `table` request on a CSV or TSV document's whole text: the edit an
/// operation makes and the table after it, or the table (`read`). Places
/// are UTF-16 code units, as the protocol's.
pub fn answer(text: &str, d: Delimiter, req: &Request) -> Result<Answer, Refused> {
    let s = read(text, d);
    // (every operation: a file replaced by a wide one while the grid is
    // shown is refused as `read` is, before anything is built)
    check_size(s.rows.len().max(1), s.columns())?;
    let at = byte_of(text, req.at).ok_or_else(|| Refused::new("That place is not in the text."))?;
    let cell = req.cell.unwrap_or_else(|| cell_at(&s, at));
    let mut out = Answer {
        edit: None,
        cursor: None,
        cell: Some(cell),
        table: None,
        became_grid: None,
        misfits: Vec::new(),
        cell_lines: Vec::new(),
    };
    if req.op == Op::Read {
        let end = units_of(text, cell_end(&s, cell));
        out.cursor = Some([end, end]);
        out.table = Some(model(text, &s)?);
        return Ok(out);
    }
    let done = operate(text, &s, d, cell, &req.op)?;
    let after = read(&done.text, d);
    out.cell = Some(done.cell);
    let end = units_of(&done.text, cell_end(&after, done.cell));
    out.cursor = Some([end, end]);
    if done.text != text {
        let (range, insert) = super::diff(text, &done.text);
        out.edit = Some(Edit {
            from: units_of(text, range.start),
            to: units_of(text, range.end),
            insert,
        });
    }
    // (an edit that takes the table past the bound is made, with no
    // table: the grid reads again, is refused, and goes to the text)
    if req.read_after {
        out.table = model(&done.text, &after).ok();
    }
    Ok(out)
}
