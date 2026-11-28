//! A CSV or TSV file as a table (DESIGN, "CSV files in the table editor"):
//! the file is the text, as for every kind, and the table editor's grid is
//! a way to edit that text. An operation on a cell, a row or a column asks
//! here for the edit it makes of the text (the `table` request's pattern,
//! the whole document being one table); the page applies it as its own
//! typing.
//!
//! **Reading** is pandoc's: a comma-separated file as RFC 4180 has it
//! (a field that begins with `"` is quoted, `""` in it is a quote, a line
//! break in it is the field's), a tab-separated file as IANA's
//! `text/tab-separated-values` has it (no quoting: a field is what lies
//! between two tabs). Rows of unequal length are read as they are; the
//! page shows the missing cells empty. Where pandoc gives up (a blank
//! line in the middle, text after a closing quote, a quote never closed)
//! this reader goes on: a blank line is a row of one empty cell, text
//! after a closing quote is the field's, an unclosed quote runs to the end.
//!
//! **Writing** changes what an operation touches and nothing else: every
//! field is kept as its bytes (its own quoting too) unless it is the cell
//! set or moves; a cell set is written with quotes only when it needs them
//! (the delimiter, a quote, a line break, a space or tab at either end); a
//! row is padded with delimiters only when a cell beyond its end is set
//! or a column moves into it. The text has `\n` line breaks only: the
//! file's own line endings are the document's (`encoding.rs`).

use std::ops::Range;

use crate::table::{
    Align, Answer, Edit, Model, ModelCell, ModelColumn, ModelPart, Op, Refused, Request, byte_of,
    units_of,
};

/// The most rows the table editor opens a file with (DESIGN, "CSV files
/// in the table editor": measured in the three engines, where the grid's
/// time grows with its cells; above it the file opens as text). Every
/// operation is bounded, `read` and `read-after` too, and [`model`] never
/// builds a table above it (DESIGN, "Security rules": a short file can be
/// a wide one).
pub const MAX_ROWS: usize = 5_000;
/// The most cells (rows by the widest row's columns).
pub const MAX_CELLS: usize = 10_000;

/// What separates a file's fields: a comma (`.csv`, with RFC 4180's
/// quoting) or a tab (`.tsv`, with none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delimiter {
    Comma,
    Tab,
}

impl Delimiter {
    /// The delimiter of the file named `path`: a tab for `.tsv`, else a
    /// comma.
    pub fn of(path: &str) -> Delimiter {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".tsv") {
            Delimiter::Tab
        } else {
            Delimiter::Comma
        }
    }

    fn byte(self) -> u8 {
        match self {
            Delimiter::Comma => b',',
            Delimiter::Tab => b'\t',
        }
    }

    fn char(self) -> char {
        self.byte() as char
    }

    /// Whether a field may be quoted.
    fn quotes(self) -> bool {
        self == Delimiter::Comma
    }
}

/// A field: where its text is (its quotes included) and what it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub raw: Range<usize>,
    pub value: String,
}

/// A row: where it is (without its line break) and its fields, at least
/// one (an empty line is one empty field).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub range: Range<usize>,
    pub fields: Vec<Field>,
}

/// A file read: its rows, and whether a line break follows the last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    pub rows: Vec<Row>,
    pub trailing: bool,
}

impl Sheet {
    /// The widest row's number of fields (at least one).
    pub fn columns(&self) -> usize {
        self.rows
            .iter()
            .map(|r| r.fields.len())
            .max()
            .unwrap_or(1)
            .max(1)
    }

    /// The value of a cell; empty beyond a row's end.
    pub fn value(&self, row: usize, col: usize) -> &str {
        self.rows
            .get(row)
            .and_then(|r| r.fields.get(col))
            .map_or("", |f| f.value.as_str())
    }
}

/// Reads `text` (with `\n` line breaks).
pub fn read(text: &str, d: Delimiter) -> Sheet {
    let b = text.as_bytes();
    let n = b.len();
    let delim = d.byte();
    let mut sheet = Sheet::default();
    if n == 0 {
        return sheet;
    }
    let mut i = 0;
    loop {
        let row_start = i;
        let mut fields = Vec::new();
        loop {
            let start = i;
            let mut value = String::new();
            if d.quotes() && i < n && b[i] == b'"' {
                i += 1;
                let mut seg = i;
                loop {
                    if i >= n {
                        value.push_str(&text[seg..i]);
                        break;
                    }
                    if b[i] == b'"' {
                        value.push_str(&text[seg..i]);
                        if i + 1 < n && b[i + 1] == b'"' {
                            value.push('"');
                            i += 2;
                            seg = i;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                // (text after the closing quote: the field's, as it is)
                let s = i;
                while i < n && b[i] != delim && b[i] != b'\n' {
                    i += 1;
                }
                value.push_str(&text[s..i]);
            } else {
                while i < n && b[i] != delim && b[i] != b'\n' {
                    i += 1;
                }
                value.push_str(&text[start..i]);
            }
            fields.push(Field {
                raw: start..i,
                value,
            });
            if i < n && b[i] == delim {
                i += 1;
                continue;
            }
            break;
        }
        sheet.rows.push(Row {
            range: row_start..i,
            fields,
        });
        if i >= n {
            return sheet;
        }
        // (a line break)
        i += 1;
        if i >= n {
            sheet.trailing = true;
            return sheet;
        }
    }
}

/// A value as a field's text: quoted only when it must be. A tab or a
/// line break cannot be in a TSV field: refused, in words.
pub fn encode(value: &str, d: Delimiter) -> Result<String, Refused> {
    let v = value.replace("\r\n", "\n").replace('\r', "\n");
    match d {
        Delimiter::Tab => {
            if v.contains(['\t', '\n']) {
                return Err(Refused::new(
                    "A cell of a TSV file cannot hold a tab or a line break: nothing was written.",
                ));
            }
            Ok(v)
        }
        Delimiter::Comma => {
            let needs = v.contains([',', '"', '\n'])
                || v.starts_with([' ', '\t'])
                || v.ends_with([' ', '\t']);
            Ok(if needs {
                format!("\"{}\"", v.replace('"', "\"\""))
            } else {
                v
            })
        }
    }
}

/// The text of rows of fields' texts.
fn join(rows: &[Vec<String>], d: Delimiter, trailing: bool) -> String {
    let mut out = String::new();
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        for (j, f) in r.iter().enumerate() {
            if j > 0 {
                out.push(d.char());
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
struct Done {
    text: String,
    cell: [usize; 2],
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
fn operate(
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
                return refuse("The table's only row cannot be deleted.");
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
                return refuse("The table's only column cannot be deleted.");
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
                "A CSV file's first row is its head, as pandoc reads it: the parts cannot be chosen.",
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
fn model(text: &str, s: &Sheet) -> Result<Model, Refused> {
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
    })
}

/// The cell that holds byte `at`.
fn cell_at(s: &Sheet, at: usize) -> [usize; 2] {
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
fn cell_end(s: &Sheet, [r, c]: [usize; 2]) -> usize {
    match s.rows.get(r) {
        Some(row) => row.fields.get(c).map_or(row.range.end, |f| f.raw.end),
        None => s.rows.last().map_or(0, |row| row.range.end),
    }
}

/// The one range of `a` that `b` changes, and its replacement.
fn diff(a: &str, b: &str) -> (Range<usize>, String) {
    let mut p = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    while !a.is_char_boundary(p) || !b.is_char_boundary(p) {
        p -= 1;
    }
    let most = a.len().min(b.len()) - p;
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
    (p..a.len() - s, b[p..b.len() - s].to_string())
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
        let (range, insert) = diff(text, &done.text);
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

#[cfg(test)]
mod tests;
