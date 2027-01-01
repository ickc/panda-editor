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
//!
//! **A window** (DESIGN, "A windowed grid"): a request reads the text once
//! into an [`Index`] (where each row starts, its lines, the columns'
//! widths: a few numbers a row, never a cell), and answers the rows and
//! columns the page asks for, at most [`MAX_ANSWER_CELLS`] cells. An
//! operation on a row or a cell reads and writes the rows around it only;
//! one on a column goes through every row, one row at a time. Nothing is
//! ever built in proportion to rows by columns (DESIGN, "Security rules":
//! a 39 KB file can be 20,000 columns by 20,000 rows).

use std::ops::Range;

use crate::table::{
    Align, Answer, Edit, Model, ModelCell, ModelColumn, ModelPart, Op, Refused, Request, Window,
    WindowAsk, byte_of, units_of,
};

/// The most rows the grid opens a file with (DESIGN, "A windowed grid":
/// measured in the three engines, where 2,000,000 rows open in 0.6 s and
/// take a key in 50 ms; past about 3,000,000 the scroll bar's box, which
/// no engine draws taller than about 15 million pixels, moves the table
/// more than a screen for a turn of the wheel). Above it the file opens as
/// text. Every operation is bounded: the reading stops there.
pub const MAX_ROWS: usize = 2_000_000;
/// The most columns (a row's fields): every answer carries each column's
/// width, about 3 MB at this bound (a key still 70 to 90 ms); the reading
/// stops there too.
pub const MAX_COLUMNS: usize = 100_000;
/// The most cells an answer holds (its window's rows, the head row
/// included, by its columns): the window is made smaller to fit.
pub const MAX_ANSWER_CELLS: usize = 20_000;
/// A column's width, in characters of its widest line, is counted up to
/// this (the grid shows a cell's text up to about this wide).
pub const WIDTH_MOST: u32 = 40;
/// The window of a request that asks for none: rows around the answer's
/// cell, and columns from the first.
const WINDOW_ROWS: usize = 100;
const WINDOW_COLUMNS: usize = 50;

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

/// A file read whole: its rows, and whether a line break follows the
/// last (the tests' and the fixtures'; a request reads an [`Index`]).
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

/// Reads the row that starts at byte `start` of `text` (with `\n` line
/// breaks): its fields, up to its line break or the text's end.
pub fn read_row(text: &str, d: Delimiter, start: usize) -> Row {
    let b = text.as_bytes();
    let n = b.len();
    let delim = d.byte();
    let mut i = start;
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
    Row {
        range: start..i,
        fields,
    }
}

/// Reads `text` (with `\n` line breaks) whole.
pub fn read(text: &str, d: Delimiter) -> Sheet {
    let n = text.len();
    let mut sheet = Sheet::default();
    if n == 0 {
        return sheet;
    }
    let mut i = 0;
    loop {
        let row = read_row(text, d, i);
        i = row.range.end;
        sheet.rows.push(row);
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

/// A text read for a request: where each row starts (in bytes and in
/// UTF-16 units), the lines of the rows before each, and each column's
/// width; no cell. About 12 bytes a row, read at a few hundred megabytes
/// a second (DESIGN, "A windowed grid").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    starts: Vec<u32>,
    units: Vec<u32>,
    /// `lines[r]`: the lines of rows `0..r` (one more than the rows).
    lines: Vec<u32>,
    /// Each column's widest line, in characters, at most [`WIDTH_MOST`].
    widths: Vec<u32>,
    trailing: bool,
    len: usize,
    total_units: u32,
}

/// The UTF-16 units a byte of UTF-8 adds: a character's first byte one,
/// two for a character beyond the basic plane.
fn units_of_byte(c: u8) -> u32 {
    if c & 0xC0 == 0x80 {
        0
    } else if c >= 0xF0 {
        2
    } else {
        1
    }
}

fn too_many_rows() -> Refused {
    Refused::too_large(format!(
        "This file is too large for the table (more than {MAX_ROWS} rows; the table shows up to {MAX_ROWS} rows and {MAX_COLUMNS} columns): it is shown as text."
    ))
}

fn too_many_columns() -> Refused {
    Refused::too_large(format!(
        "This file is too large for the table (a row of more than {MAX_COLUMNS} cells; the table shows up to {MAX_ROWS} rows and {MAX_COLUMNS} columns): it is shown as text."
    ))
}

/// Reads `text`'s rows' places, lines and widths; refused, in the words
/// the page shows, as soon as it passes [`MAX_ROWS`] or [`MAX_COLUMNS`].
pub fn index(text: &str, d: Delimiter) -> Result<Index, Refused> {
    let b = text.as_bytes();
    let n = b.len();
    let delim = d.byte();
    let quotes = d.quotes();
    let mut ix = Index {
        lines: vec![0],
        len: n,
        ..Index::default()
    };
    if n == 0 {
        return Ok(ix);
    }
    // (the library's files are at most 16 MB: places fit in 32 bits)
    if u32::try_from(n).is_err() {
        return Err(too_many_rows());
    }
    let mut u: u32 = 0;
    let mut i = 0;
    let mut lines: u32 = 0;
    loop {
        if ix.starts.len() >= MAX_ROWS {
            return Err(too_many_rows());
        }
        ix.starts.push(i as u32);
        ix.units.push(u);
        let mut col = 0;
        let mut row_lines = 1;
        loop {
            // one field: its widest line and its lines
            let (mut w, mut widest, mut field_lines) = (0u32, 0u32, 1u32);
            if quotes && i < n && b[i] == b'"' {
                i += 1;
                u += 1;
                while i < n {
                    let c = b[i];
                    if c == b'"' {
                        if i + 1 < n && b[i + 1] == b'"' {
                            i += 2;
                            u += 2;
                            w += 1;
                            continue;
                        }
                        i += 1;
                        u += 1;
                        break;
                    }
                    if c == b'\n' {
                        field_lines += 1;
                        widest = widest.max(w);
                        w = 0;
                    } else if c & 0xC0 != 0x80 {
                        w += 1;
                    }
                    u += units_of_byte(c);
                    i += 1;
                }
            }
            while i < n {
                let c = b[i];
                if c == delim || c == b'\n' {
                    break;
                }
                if c & 0xC0 != 0x80 {
                    w += 1;
                }
                u += units_of_byte(c);
                i += 1;
            }
            widest = widest.max(w).min(WIDTH_MOST);
            if col == ix.widths.len() {
                if col >= MAX_COLUMNS {
                    return Err(too_many_columns());
                }
                ix.widths.push(0);
            }
            ix.widths[col] = ix.widths[col].max(widest);
            row_lines = row_lines.max(field_lines);
            col += 1;
            if i < n && b[i] == delim {
                i += 1;
                u += 1;
                continue;
            }
            break;
        }
        lines = lines.saturating_add(row_lines);
        ix.lines.push(lines);
        if i >= n {
            break;
        }
        // (a line break)
        i += 1;
        u += 1;
        if i >= n {
            ix.trailing = true;
            break;
        }
    }
    ix.total_units = u;
    Ok(ix)
}

impl Index {
    /// The rows read (none for an empty text, which the page shows as one
    /// empty cell).
    pub fn rows(&self) -> usize {
        self.starts.len()
    }

    /// The widest row's number of fields (at least one).
    pub fn columns(&self) -> usize {
        self.widths.len().max(1)
    }

    /// Where row `r` starts and ends (without its line break).
    fn range(&self, r: usize) -> Range<usize> {
        let start = self.starts[r] as usize;
        let end = match self.starts.get(r + 1) {
            Some(&next) => next as usize - 1,
            None => self.len - usize::from(self.trailing),
        };
        start..end
    }

    /// The row whose text (or line break after it) holds byte `at`: the
    /// last one that starts at or before it.
    fn row_of_byte(&self, at: usize) -> usize {
        self.starts
            .partition_point(|&s| s as usize <= at)
            .saturating_sub(1)
    }

    /// The UTF-16 place of byte `at` (found from its row's start).
    fn units_at(&self, text: &str, at: usize) -> u32 {
        if self.starts.is_empty() {
            return units_of(text, at);
        }
        let r = self.row_of_byte(at);
        let s = self.starts[r] as usize;
        self.units[r] + units_of(&text[s..], at - s)
    }

    /// The byte of UTF-16 place `units`, if it is one.
    fn byte_at(&self, text: &str, units: u32) -> Option<usize> {
        if self.starts.is_empty() || units > self.total_units {
            return byte_of(text, units);
        }
        let r = self
            .units
            .partition_point(|&u| u <= units)
            .saturating_sub(1);
        let s = self.starts[r] as usize;
        byte_of(&text[s..], units - self.units[r]).map(|b| b + s)
    }

    /// The lines of the body's rows (rows 1 on) before row `r`.
    fn body_lines(&self, r: usize) -> usize {
        let at = |k: usize| self.lines.get(k.min(self.rows())).copied().unwrap_or(0) as usize;
        at(r.max(1)) - at(1)
    }

    /// The body's row that holds its line `line` (lines counted from 0).
    fn row_of_line(&self, line: usize) -> usize {
        let base = self.lines.get(1).copied().unwrap_or(0) as usize;
        let target = base.saturating_add(line);
        let r = self
            .lines
            .partition_point(|&l| l as usize <= target)
            .saturating_sub(1);
        r.max(1)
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

/// Rows of fields' texts written out, and where each row starts and each
/// of its fields ends in what was written (the last end is the row's).
fn join<S: AsRef<str>>(
    rows: &[Vec<S>],
    d: Delimiter,
    out: &mut String,
) -> Vec<(usize, Vec<usize>)> {
    let mut places = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let start = out.len();
        let mut ends = Vec::with_capacity(r.len());
        for (j, f) in r.iter().enumerate() {
            if j > 0 {
                out.push(d.char());
            }
            out.push_str(f.as_ref());
            ends.push(out.len());
        }
        places.push((start, ends));
    }
    places
}

/// Whether rows written out end with a row of one empty field, which
/// needs a line break after it or it is not read back.
fn last_empty<S: AsRef<str>>(rows: &[Vec<S>]) -> bool {
    rows.last()
        .is_some_and(|r| r.len() == 1 && r[0].as_ref().is_empty())
}

/// What an operation did: the text after it (`None`: unchanged), and the
/// cell selected then and the byte where its text ends in that text.
struct Done {
    text: Option<String>,
    cell: [usize; 2],
    end: usize,
}

fn refuse<T>(why: &str) -> Result<T, Refused> {
    Err(Refused::new(why.to_owned()))
}

/// The fields' texts of row `r`.
fn raw_fields(text: &str, d: Delimiter, ix: &Index, r: usize) -> Vec<String> {
    read_row(text, d, ix.starts[r] as usize)
        .fields
        .iter()
        .map(|f| text[f.raw.clone()].to_string())
        .collect()
}

/// Does `op` on `cell` of `text`.
fn operate(
    text: &str,
    ix: &Index,
    d: Delimiter,
    cell: [usize; 2],
    op: &Op,
) -> Result<Done, Refused> {
    let ncols = ix.columns();
    let nrows = ix.rows().max(1);
    let [r, c] = cell;
    if r >= nrows || c >= ncols {
        return refuse("That cell is not in the table.");
    }
    match op {
        Op::SetText { .. }
        | Op::InsertRow { .. }
        | Op::DeleteRow
        | Op::DeleteRows { .. }
        | Op::MoveRow { .. } => operate_rows(text, ix, d, cell, op),
        Op::Paste { cells } => paste(text, ix, d, cell, cells),
        Op::InsertColumn { .. } | Op::DeleteColumn | Op::MoveColumn { .. } => {
            operate_columns(text, ix, d, cell, op)
        }
        Op::Merge { .. } | Op::Split => refuse("A CSV file has no merged cells."),
        Op::Align { .. } | Op::Realign => refuse("A CSV file has no alignment."),
        Op::Caption { .. } => refuse("A CSV file has no caption."),
        Op::Part { .. } => refuse(
            "A CSV file’s first row is its head, as pandoc reads it: the parts cannot be chosen.",
        ),
        _ => refuse("That is not done in a CSV file."),
    }
}

/// A cell set, a row inserted, deleted or moved, rows deleted: the rows
/// around the cell's (the one before, its own or the ones deleted, the one
/// after) read, changed and written again in their place; the rest of the
/// text is not read.
fn operate_rows(
    text: &str,
    ix: &Index,
    d: Delimiter,
    cell: [usize; 2],
    op: &Op,
) -> Result<Done, Refused> {
    let real = ix.rows();
    let ncols = ix.columns();
    let [r, c] = cell;
    let n = match op {
        Op::DeleteRows { rows } => (*rows).max(1),
        _ => 1,
    };
    let lo = r.saturating_sub(1).min(real);
    let hi = (r + n + 1).min(real);
    let mut rows: Vec<Vec<String>> = (lo..hi).map(|k| raw_fields(text, d, ix, k)).collect();
    let lr = r - lo;
    let unchanged = |cell: [usize; 2]| -> Result<Done, Refused> {
        let end = cell_end(text, d, ix, cell);
        Ok(Done {
            text: None,
            cell,
            end,
        })
    };
    let cell = match op {
        Op::SetText { text: value } => {
            let field = encode(value, d)?;
            let norm = value.replace("\r\n", "\n").replace('\r', "\n");
            if rows.is_empty() {
                if value.is_empty() {
                    return unchanged(cell);
                }
                rows.push(vec![String::new()]);
            }
            let row = &mut rows[lr];
            let had = row.len() > c;
            if !had {
                // (a cell beyond the row's end: padded only when it is set)
                if value.is_empty() {
                    return unchanged(cell);
                }
                row.resize(c + 1, String::new());
            }
            // (the same value: the field keeps its own quoting)
            let same = had && real > r && {
                let now = read_row(text, d, ix.starts[r] as usize);
                now.fields[c].value == norm
            };
            if same {
                return unchanged(cell);
            }
            row[c] = field;
            [r, c]
        }
        Op::InsertRow { below } => {
            if rows.is_empty() {
                rows.push(vec![String::new()]);
            }
            let at = if *below { lr + 1 } else { lr };
            rows.insert(at, vec![String::new(); ncols]);
            [lo + at, c]
        }
        Op::DeleteRow => {
            if real <= 1 {
                return refuse("The table’s only row cannot be deleted.");
            }
            rows.remove(lr);
            [r.min(real - 2), c]
        }
        Op::DeleteRows { .. } => {
            if r + n > real {
                return refuse("Those rows are not all in the table.");
            }
            if n >= real {
                return refuse("The table’s rows cannot all be deleted: one is left.");
            }
            rows.drain(lr..lr + n);
            [r.min(real - n - 1), c]
        }
        Op::MoveRow { down } => {
            let other = if *down { r + 1 } else { r.wrapping_sub(1) };
            if other >= real || r >= real {
                return refuse(if *down {
                    "The last row cannot move down."
                } else {
                    "The first row cannot move up."
                });
            }
            rows.swap(lr, other - lo);
            [other, c]
        }
        _ => unreachable!("not a row’s operation"),
    };
    // the rows' text replaced: from the first's start to the last's end,
    // with the text's last line break when the last is the text's last
    let from = if lo < real {
        ix.starts[lo] as usize
    } else {
        text.len()
    };
    let to = if hi == real {
        text.len()
    } else {
        ix.starts[hi] as usize - 1
    };
    let mut out = String::with_capacity(text.len() + 64);
    out.push_str(&text[..from]);
    let places = join(&rows, d, &mut out);
    if hi == real && (ix.trailing || last_empty(&rows)) {
        out.push('\n');
    }
    out.push_str(&text[to..]);
    let (start, ends) = &places[cell[0] - lo];
    let end = ends.get(cell[1]).or(ends.last()).copied().unwrap_or(*start);
    Ok(Done {
        text: (out != text).then_some(out),
        cell,
        end,
    })
}

/// A block of values put from `cell` on: the rows it covers written again
/// (a value that is a field's own keeps the field's quoting), rows added
/// where it goes past the last. Where it goes past the last column, the
/// full rows grow with it, as when a column is inserted.
fn paste(
    text: &str,
    ix: &Index,
    d: Delimiter,
    [r, c]: [usize; 2],
    cells: &[Vec<String>],
) -> Result<Done, Refused> {
    let [h, w] = crate::table::block_size(cells)?;
    if r.saturating_add(h) > MAX_ROWS {
        return Err(too_many_rows());
    }
    if c.saturating_add(w) > MAX_COLUMNS {
        return Err(too_many_columns());
    }
    let real = ix.rows();
    let ncols = ix.columns();
    let grows = c + w > ncols;
    let lo = if grows { 0 } else { r.min(real) };
    let hi = if grows { real } else { (r + h).min(real) };
    let mut rows: Vec<Vec<String>> = (lo..hi).map(|k| raw_fields(text, d, ix, k)).collect();
    if grows {
        for row in &mut rows {
            if row.len() == ncols {
                row.resize(c + w, String::new());
            }
        }
    }
    while lo + rows.len() < r + h {
        rows.push(vec![String::new(); ncols.max(c + w)]);
    }
    for (i, values) in cells.iter().enumerate() {
        let row = &mut rows[r + i - lo];
        let now = (r + i < real).then(|| read_row(text, d, ix.starts[r + i] as usize).fields);
        for j in 0..w {
            let value = values.get(j).map_or("", String::as_str);
            let norm = value.replace("\r\n", "\n").replace('\r', "\n");
            if let Some(f) = now.as_ref().and_then(|f| f.get(c + j))
                && f.value == norm
            {
                continue;
            }
            // (a row is not made longer for nothing)
            if row.len() <= c + j {
                if value.is_empty() {
                    continue;
                }
                row.resize(c + j + 1, String::new());
            }
            row[c + j] = encode(value, d)?;
        }
    }
    let from = if lo < real {
        ix.starts[lo] as usize
    } else {
        text.len()
    };
    let to = if hi == real {
        text.len()
    } else {
        ix.starts[hi] as usize - 1
    };
    let mut out = String::with_capacity(text.len() + 64);
    out.push_str(&text[..from]);
    let places = join(&rows, d, &mut out);
    if hi == real && (ix.trailing || last_empty(&rows)) {
        out.push('\n');
    }
    out.push_str(&text[to..]);
    let (start, ends) = &places[r - lo];
    let end = ends.get(c).or(ends.last()).copied().unwrap_or(*start);
    Ok(Done {
        text: (out != text).then_some(out),
        cell: [r, c],
        end,
    })
}

/// What a column's operation does to a row's fields.
type RowChange = Box<dyn Fn(&mut Vec<&str>)>;

/// A column inserted, deleted or moved: every row read and written again,
/// one at a time.
fn operate_columns(
    text: &str,
    ix: &Index,
    d: Delimiter,
    cell: [usize; 2],
    op: &Op,
) -> Result<Done, Refused> {
    let ncols = ix.columns();
    let [r, c] = cell;
    let (cell, apply): ([usize; 2], RowChange) = match op {
        Op::InsertColumn { right } => {
            let k = if *right { c + 1 } else { c };
            (
                [r, k],
                Box::new(move |row: &mut Vec<&str>| {
                    // (a row is changed only where it has a field to move
                    // aside; a new last column is added to the full rows)
                    if row.len() > k || (k == ncols && row.len() == ncols) {
                        row.insert(k, "");
                    }
                }),
            )
        }
        Op::DeleteColumn => {
            if ncols <= 1 {
                return refuse("The table’s only column cannot be deleted.");
            }
            (
                [r, c.min(ncols - 2)],
                Box::new(move |row: &mut Vec<&str>| {
                    if row.len() > c {
                        row.remove(c);
                        if row.is_empty() {
                            row.push("");
                        }
                    }
                }),
            )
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
            (
                [r, other],
                Box::new(move |row: &mut Vec<&str>| {
                    if row.len() > b {
                        row.swap(a, b);
                    } else if row.len() == b && !row[a].is_empty() {
                        // (the field moves beyond the row's end: padded)
                        let f = std::mem::take(&mut row[a]);
                        row.push(f);
                    }
                }),
            )
        }
        _ => unreachable!("not a column’s operation"),
    };
    let real = ix.rows();
    if real == 0 {
        return Ok(Done {
            text: None,
            cell,
            end: 0,
        });
    }
    let mut out = String::with_capacity(text.len() + real);
    let mut end = 0;
    let mut empty_last = false;
    for (k, &start) in ix.starts.iter().enumerate().take(real) {
        let row = read_row(text, d, start as usize);
        let mut fields: Vec<&str> = row.fields.iter().map(|f| &text[f.raw.clone()]).collect();
        apply(&mut fields);
        if k > 0 {
            out.push('\n');
        }
        for (j, f) in fields.iter().enumerate() {
            if j > 0 {
                out.push(d.char());
            }
            out.push_str(f);
            if k == cell[0] && j == cell[1] {
                end = out.len();
            }
        }
        if k == cell[0] && cell[1] >= fields.len() {
            end = out.len();
        }
        empty_last = fields.len() == 1 && fields[0].is_empty();
    }
    if ix.trailing || empty_last {
        out.push('\n');
    }
    Ok(Done {
        text: (out != text).then_some(out),
        cell,
        end,
    })
}

/// The window an answer holds: the rows and columns asked for (or around
/// the cell), moved the least to hold the cell when `hold` (an
/// operation's), at most [`MAX_ANSWER_CELLS`] cells with the head row's.
fn window(
    ix: &Index,
    ask: Option<&WindowAsk>,
    cell: [usize; 2],
    hold: bool,
) -> (Range<usize>, Range<usize>) {
    let nrows = ix.rows().max(1);
    let ncols = ix.columns();
    // (an operation's cell may be past the table after it: a row deleted
    // in a column that only that row had)
    let cell = [cell[0].min(nrows - 1), cell[1].min(ncols - 1)];
    // the columns
    let [a, b] = ask.map_or([0, WINDOW_COLUMNS], |w| w.columns);
    let width = b
        .saturating_sub(a)
        .clamp(1, (MAX_ANSWER_CELLS / 2).max(1))
        .min(ncols);
    let mut c0 = a.min(ncols - width);
    if hold && cell[1] < c0 {
        c0 = cell[1];
    } else if hold && cell[1] >= c0 + width {
        c0 = cell[1] + 1 - width;
    }
    let cols = c0..c0 + width;
    // the body's rows (the head row is in every answer)
    let most = (MAX_ANSWER_CELLS / width).saturating_sub(1).max(1);
    let n = ask
        .map_or(WINDOW_ROWS, |w| w.rows)
        .clamp(1, most)
        .min(nrows - 1);
    let first = match ask {
        Some(WindowAsk { line: Some(l), .. }) => ix.row_of_line(*l),
        Some(WindowAsk { row: Some(r), .. }) => *r,
        _ => cell[0].saturating_sub(n / 2),
    };
    let mut r0 = first.clamp(1, nrows - n);
    if hold && cell[0] >= 1 {
        if cell[0] < r0 {
            r0 = cell[0];
        } else if cell[0] >= r0 + n {
            r0 = cell[0] + 1 - n;
        }
    }
    (r0..r0 + n, cols)
}

/// The table as a page gets it: the head row's cells and the window's
/// rows', in the window's columns, the missing ones of a short row empty;
/// every column's width; the rows' lines (DESIGN, "A windowed grid").
fn model(
    text: &str,
    d: Delimiter,
    ix: &Index,
    ask: Option<&WindowAsk>,
    cell: [usize; 2],
    hold: bool,
) -> Model {
    let nrows = ix.rows().max(1);
    let ncols = ix.columns();
    let (rows, cols) = window(ix, ask, cell, hold);
    let mut cells = Vec::with_capacity((rows.len() + 1) * cols.len());
    for row in std::iter::once(0).chain(rows.clone()) {
        let fields = if row < ix.rows() {
            read_row(text, d, ix.starts[row] as usize).fields
        } else {
            Vec::new()
        };
        let mut fields = fields.into_iter().skip(cols.start);
        for col in cols.clone() {
            cells.push(ModelCell {
                row,
                col,
                rows: 1,
                cols: 1,
                text: fields.next().map(|f| f.value).unwrap_or_default(),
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
    Model {
        kind: "csv".into(),
        columns: (0..ncols)
            .map(|c| ModelColumn {
                align: Align::Default,
                width: ix.widths.get(c).copied().unwrap_or(0) as usize,
            })
            .collect(),
        parts,
        rows: nrows,
        cells,
        from: 0,
        to: ix.total_units,
        caption: None,
        window: Some(Box::new(Window {
            before: ix.body_lines(rows.start),
            lines: ix.body_lines(nrows),
            rows: [rows.start, rows.end],
            columns: [cols.start, cols.end],
            heights: rows
                .map(|r| (ix.lines[r + 1] - ix.lines[r]) as usize)
                .collect(),
        })),
    }
}

/// The cell that holds byte `at`.
fn cell_at(text: &str, d: Delimiter, ix: &Index, at: usize) -> [usize; 2] {
    if ix.rows() == 0 {
        return [0, 0];
    }
    let r = ix.row_of_byte(at);
    let range = ix.range(r);
    if at > range.end {
        return [r, 0];
    }
    let row = read_row(text, d, range.start);
    let c = row
        .fields
        .iter()
        .position(|f| at <= f.raw.end)
        .unwrap_or(row.fields.len() - 1);
    [r, c]
}

/// Where a cell's text ends in the text (its row's end beyond it).
fn cell_end(text: &str, d: Delimiter, ix: &Index, [r, c]: [usize; 2]) -> usize {
    if ix.rows() == 0 {
        return 0;
    }
    let r = r.min(ix.rows() - 1);
    let row = read_row(text, d, ix.starts[r] as usize);
    row.fields.get(c).map_or(row.range.end, |f| f.raw.end)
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
/// operation makes and the table's window after it, or the table's window
/// (`read`). Places are UTF-16 code units, as the protocol's.
pub fn answer(text: &str, d: Delimiter, req: &Request) -> Result<Answer, Refused> {
    // (every operation: a file replaced by a wide one while the grid is
    // shown is refused as `read` is, before anything is built)
    let ix = index(text, d)?;
    answer_with(text, d, &ix, req)
}

/// [`answer`] with the text's [`Index`] read already.
pub fn answer_with(text: &str, d: Delimiter, ix: &Index, req: &Request) -> Result<Answer, Refused> {
    let cell = match req.cell {
        Some(c) => c,
        None => {
            let at = ix
                .byte_at(text, req.at)
                .ok_or_else(|| Refused::new("That place is not in the text."))?;
            cell_at(text, d, ix, at)
        }
    };
    let mut out = Answer {
        edit: None,
        cursor: None,
        cell: Some(cell),
        table: None,
        became_grid: None,
        misfits: Vec::new(),
        cell_lines: Vec::new(),
    };
    let window = req.window.as_ref();
    if req.op == Op::Read {
        let end = ix.units_at(text, cell_end(text, d, ix, cell));
        out.cursor = Some([end, end]);
        out.table = Some(model(text, d, ix, window, cell, false));
        return Ok(out);
    }
    let done = operate(text, ix, d, cell, &req.op)?;
    out.cell = Some(done.cell);
    let Some(after) = done.text else {
        let end = ix.units_at(text, done.end);
        out.cursor = Some([end, end]);
        if req.read_after {
            out.table = Some(model(text, d, ix, window, done.cell, true));
        }
        return Ok(out);
    };
    let (range, insert) = diff(text, &after);
    out.edit = Some(Edit {
        from: ix.units_at(text, range.start),
        to: ix.units_at(text, range.end),
        insert,
    });
    // (an edit that takes the table past the bound is made, with no
    // table: the grid reads again, is refused, and goes to the text)
    let ix2 = if req.read_after {
        index(&after, d).ok()
    } else {
        None
    };
    let end = match &ix2 {
        Some(ix2) => ix2.units_at(&after, done.end),
        None => units_of(&after, done.end),
    };
    out.cursor = Some([end, end]);
    if let Some(ix2) = &ix2 {
        out.table = Some(model(&after, d, ix2, window, done.cell, true));
    }
    Ok(out)
}

#[cfg(test)]
mod reference;
#[cfg(test)]
mod tests;
