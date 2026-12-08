//! Jupyter notebooks edited as one text (DESIGN.md, "Notebooks: the text
//! and the file"). A notebook's text is Jupytext's Markdown, exactly as
//! `jupytext --to md` writes it; a text is put back into the notebook's
//! JSON by splicing: what did not change is copied from the file, byte for
//! byte, whatever its formatting. Outputs are kept and shown, never run.
//!
//! Jupytext's rules are ported from Jupytext 1.19.7 (MIT, Copyright (c)
//! 2018-2026 Marc Wouts: `LICENSE-jupytext.txt` beside this file); the
//! header's YAML is written by PyYAML's rules (MIT: `LICENSE-pyyaml.txt`).

mod json;
mod jupytext;
mod meta;
mod outputs;
mod py;
mod text;
mod yaml;

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

pub use jupytext::{Cell, CellType, JUPYTEXT_VERSION};
pub use outputs::{
    FIGURE, FIGURE_MAX, HTML_MAX, IMAGE_MAX, JAVASCRIPT, LIVE_MAX, Live, LivePart, Output,
    OutputKind, Outputs, Repr, ReprKind, TEXT_MAX, TEXT_MAX_LINES, brings_scripts, scripts_only,
};
pub use py::{Map, Val as Value};
pub use text::{TextNotebook, ipynb_to_text, is_text_notebook, read_text_notebook, text_to_ipynb};

use json::{Kind, Node, Style};
use jupytext::{ReadCell, Reading, Written};

/// Why a file is not opened as a notebook, or a text not put back: a
/// sentence for a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotebookError {
    /// The file is not JSON.
    NotJson { at: usize, what: &'static str },
    /// JSON, but not a notebook.
    NotNotebook(String),
    /// A notebook of another format than 4.
    Version(String),
    /// A request the notebook cannot satisfy (a cell that is not there, or
    /// not a code cell).
    Request(String),
    /// A save that would not give what was asked (a bug: nothing is
    /// written).
    Internal(String),
    /// An edit inside cells the reading takes for other cells (an unclosed
    /// `'''` or fence reads several cells as one): putting it back would
    /// drop cells and their outputs that the person did not remove, so
    /// nothing is written. `first` and `last` are
    /// the cells concerned (from 0), `read_as` how many cells the text
    /// shows for them, `line` the first line of `first`'s source.
    Misread {
        first: usize,
        last: usize,
        read_as: usize,
        line: String,
    },
    /// A cell the save would write does not read back from the written
    /// notebook's text as itself: a fault of
    /// Panda's, so nothing is written. `cell` is that cell (from 0), `line`
    /// its first line that is not blank.
    ReadsBack { cell: usize, line: String },
    /// A cell the edit did not touch that the text now reads as part of
    /// another (a fence left open runs on into it):
    /// the save would drop it, so nothing is written. `cell` is that cell
    /// (from 0), `line` its first line that is not blank. While a fence is
    /// being typed this is a moment's state: the server waits for a long
    /// pause before telling ([`NotebookError::waits`]).
    Joined { cell: usize, line: String },
    /// A cell the edit did not touch that the save would rewrite with
    /// lines of another cell (an edit that makes the
    /// next cell's text read as part of it, an indented line after blank
    /// lines continuing a Markdown cell): nothing is written. `cell` is
    /// that cell (from 0), `line` its first line that is not blank. Waits
    /// like [`NotebookError::Joined`].
    Rewritten { cell: usize, line: String },
}

impl NotebookError {
    /// Whether the refusal may be a moment's typing (a fence opened and not
    /// yet closed), for a saver to wait on before it tells the person.
    pub fn waits(&self) -> bool {
        matches!(
            self,
            NotebookError::Joined { .. } | NotebookError::Rewritten { .. }
        )
    }
}

impl fmt::Display for NotebookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotebookError::NotJson { at, what } => write!(
                f,
                "This file is not a Jupyter notebook: it is not valid JSON ({what}, at byte {at})."
            ),
            NotebookError::NotNotebook(why) => {
                write!(f, "This file is not a Jupyter notebook: {why}.")
            }
            NotebookError::Version(v) => write!(
                f,
                "This notebook is in nbformat {v}; Panda opens nbformat 4 only (Jupyter's `jupyter nbconvert --to notebook --inplace` converts it)."
            ),
            NotebookError::Request(why) => write!(f, "{why}."),
            NotebookError::Internal(why) => {
                write!(
                    f,
                    "The notebook was not changed: putting the text back went wrong ({why})."
                )
            }
            NotebookError::Misread {
                first,
                last,
                read_as,
                line,
            } => {
                let (a, b) = (first + 1, last + 1);
                let shown = match read_as {
                    0 => "as no cell".to_string(),
                    1 => "as one cell".to_string(),
                    k if *k == b - a + 1 => "as other cells".to_string(),
                    k => format!("as {k} cells"),
                };
                let which = if a == b {
                    format!("its cell {a} {shown}")
                } else {
                    format!("its cells {a} to {b} {shown}")
                };
                let place = if a == b { "in it" } else { "inside them" };
                let them = if a == b { "it" } else { "them" };
                write!(
                    f,
                    "Panda reads {which}, because cell {a} (\u{201c}{line}\u{201d}) leaves open something its own text does not close (a `'''` string, a code fence) or holds a stray marker of Jupytext's format. An edit {place} cannot be put back cell by cell without losing or changing cells, so the notebook on disk is unchanged. To edit {them} here, first make cell {a} read as itself (close what it opens, or take the stray marker away), in Jupyter or here: an edit that does only that is saved."
                )
            }
            NotebookError::ReadsBack { cell, line } => write!(
                f,
                "Panda would read its cell {} (\u{201c}{line}\u{201d}) back, once written, otherwise than this text shows it, so the notebook on disk is unchanged. Unless the cell holds a stray marker of Jupytext's format (`<!-- #endregion -->`, `<!-- #endraw -->`), this is a fault of Panda's, to report.",
                cell + 1
            ),
            NotebookError::Joined { cell, line } => write!(
                f,
                "Panda reads its cell {n} (\u{201c}{line}\u{201d}) as part of another cell in this text, because something the edit leaves open (a code fence, a `'''` string) runs on into it. Saved, cell {n} would be lost, with its outputs, so the notebook on disk is unchanged. Close what is left open and the text is saved; to join two cells on purpose, remove what separates them.",
                n = cell + 1
            ),
            NotebookError::Rewritten { cell, line } => write!(
                f,
                "Panda reads lines of another cell as part of its cell {n} (\u{201c}{line}\u{201d}) in this text, though the edit does not touch cell {n}: after blank lines, an indented line continues a Markdown cell, and a fence or marker left open runs on. Saved, cell {n} would be rewritten with them and the other cell lost, so the notebook on disk is unchanged. Undo what joins them (a Markdown cell can hold such lines between `<!-- #region -->` and `<!-- #endregion -->`); to join two cells on purpose, remove what separates them.",
                n = cell + 1
            ),
        }
    }
}

impl std::error::Error for NotebookError {}

/// One cell of the file: what Jupytext sees of it, and its place.
#[derive(Clone, Debug)]
struct FileCell {
    cell: Cell,
    id: Option<String>,
}

/// What reading the notebook's own text gave, kept to tell, at a save,
/// what the person changed from what is merely read differently.
#[derive(Clone, Debug)]
struct Base {
    lines: Vec<(usize, usize)>,
    reading: Reading,
    /// For each run of cells read alike (a "block"): the reading's cells
    /// and the notebook's cells (indices into `written.chunks`).
    blocks: Vec<(Range<usize>, Range<usize>)>,
    /// For each reading cell, its block.
    block_of: Vec<usize>,
    /// For each notebook cell, its reading when the two are one to one.
    own: Vec<Option<Cell>>,
    /// The header's lines that must be the same for it to be unchanged.
    header_end: usize,
}

/// A notebook file: its bytes, where its parts are, its text.
#[derive(Clone, Debug)]
pub struct Notebook {
    /// shared: a notebook kept as it was costs no copy of its file
    bytes: Arc<Vec<u8>>,
    root: Node,
    style: Style,
    minor: i64,
    metadata: Map,
    cells: Vec<FileCell>,
    written: Written,
    base: Base,
}

/// The result of putting a text back: the notebook (its bytes are what a
/// save writes), whether anything changed, and what was not done.
#[derive(Clone, Debug)]
pub struct Saved {
    pub notebook: Notebook,
    pub changed: bool,
    /// Sentences for a person: a header that could not be read, and the
    /// like.
    pub notes: Vec<String>,
    /// For each cell of `notebook`, the cell of the notebook the text was
    /// put into that it is (matched, kept or changed), `None` for a new
    /// cell: how a cell is followed from one save to the next (power mode
    /// writes a running cell's outputs into it).
    pub from: Vec<Option<usize>>,
}

/// A cell of a text, for an editor: its kind, its bytes in the text, the
/// language a code cell's fence names, and (for a notebook's text) the
/// notebook's cell it stands for, whose outputs to show under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextCell {
    pub kind: CellType,
    pub range: Range<usize>,
    pub language: Option<String>,
    pub notebook_cell: Option<usize>,
}

/// A text's parts: its header's bytes and its cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub header: Range<usize>,
    pub cells: Vec<TextCell>,
}

fn not_notebook(why: impl Into<String>) -> NotebookError {
    NotebookError::NotNotebook(why.into())
}

fn int_of(bytes: &[u8], n: &Node) -> Option<i64> {
    match n.kind {
        Kind::Num => std::str::from_utf8(&bytes[n.start..n.end])
            .ok()?
            .parse()
            .ok(),
        _ => None,
    }
}

fn val_of(bytes: &[u8], n: &Node) -> Result<py::Val, NotebookError> {
    json::val_at(bytes, n.start).map_err(|e| NotebookError::NotJson {
        at: e.at,
        what: e.what,
    })
}

fn map_of(bytes: &[u8], n: &Node, what: &str) -> Result<Map, NotebookError> {
    match val_of(bytes, n)? {
        py::Val::Map(m) => Ok(m),
        _ => Err(not_notebook(format!("{what} is not an object"))),
    }
}

/// A cell's source: one string, or a list of strings joined.
fn source_of<'a>(bytes: &'a [u8], n: &Node) -> Option<Cow<'a, str>> {
    match &n.kind {
        Kind::Str { .. } => Some(json::str_at(bytes, n)),
        Kind::Arr(items) => {
            let mut s = String::new();
            for it in items {
                if !it.is_str() {
                    return None;
                }
                s.push_str(&json::str_at(bytes, it));
            }
            Some(Cow::Owned(s))
        }
        _ => None,
    }
}

/// Lines of a text as Python counts them, as byte ranges (without breaks).
fn line_spans(text: &str) -> Vec<(usize, usize)> {
    py::line_ranges(text)
        .into_iter()
        .map(|(a, b, _)| (a, b))
        .collect()
}

impl Notebook {
    /// Read an `.ipynb` file (nbformat 4, any minor version): refused,
    /// with a sentence, when it is not one.
    pub fn read(bytes: Vec<u8>) -> Result<Notebook, NotebookError> {
        let (root, seen) = json::parse(&bytes).map_err(|e| NotebookError::NotJson {
            at: e.at,
            what: e.what,
        })?;
        if root.members().is_none() {
            return Err(not_notebook("its JSON is not an object"));
        }
        let major = root
            .get("nbformat")
            .ok_or_else(|| not_notebook("it has no `nbformat`"))?;
        let minor = root.get("nbformat_minor");
        let major =
            int_of(&bytes, major).ok_or_else(|| not_notebook("its `nbformat` is not a number"))?;
        let minor = minor.and_then(|m| int_of(&bytes, m));
        if major != 4 {
            let v = match minor {
                Some(m) => format!("{major}.{m}"),
                None => major.to_string(),
            };
            return Err(NotebookError::Version(v));
        }
        let minor =
            minor.ok_or_else(|| not_notebook("its `nbformat_minor` is missing or not a number"))?;
        let metadata = match root.get("metadata") {
            Some(m) if m.members().is_some() => map_of(&bytes, m, "its metadata")?,
            _ => return Err(not_notebook("it has no metadata object")),
        };
        let cells_node = root
            .get("cells")
            .ok_or_else(|| not_notebook("it has no `cells`"))?;
        let items = cells_node
            .items()
            .ok_or_else(|| not_notebook("its `cells` is not a list"))?;
        let mut cells = Vec::with_capacity(items.len());
        for (i, c) in items.iter().enumerate() {
            let n = i + 1;
            if c.members().is_none() {
                return Err(not_notebook(format!("its cell {n} is not an object")));
            }
            let kind = c
                .get("cell_type")
                .filter(|t| t.is_str())
                .map(|t| json::str_at(&bytes, t))
                .ok_or_else(|| not_notebook(format!("its cell {n} has no `cell_type`")))?;
            let kind = CellType::from_name(&kind).ok_or_else(|| {
                not_notebook(format!("its cell {n} is of an unknown type ({kind})"))
            })?;
            let source = c
                .get("source")
                .and_then(|s| source_of(&bytes, s))
                .ok_or_else(|| {
                    not_notebook(format!(
                        "its cell {n} has no source (a string or a list of strings)"
                    ))
                })?
                .into_owned();
            let metadata = match c.get("metadata") {
                Some(m) if m.members().is_some() => map_of(&bytes, m, "a cell's metadata")?,
                _ => return Err(not_notebook(format!("its cell {n} has no metadata object"))),
            };
            let id = c
                .get("id")
                .filter(|x| x.is_str())
                .map(|x| json::str_at(&bytes, x).into_owned());
            cells.push(FileCell {
                cell: Cell {
                    kind,
                    source,
                    metadata,
                },
                id,
            });
        }
        let style = Style::of(&bytes, &root, seen);
        let logical: Vec<Cell> = cells.iter().map(|c| c.cell.clone()).collect();
        let written = jupytext::write(&metadata, &logical);
        let base = base_of(&written, &logical, &metadata);
        Ok(Notebook {
            bytes: Arc::new(bytes),
            root,
            style,
            minor,
            metadata,
            cells,
            written,
            base,
        })
    }

    /// The file's bytes (what a save writes).
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        Arc::try_unwrap(self.bytes).unwrap_or_else(|b| (*b).clone())
    }

    /// The notebook's text: Jupytext's Markdown, as `jupytext --to md`
    /// writes it.
    pub fn text(&self) -> &str {
        &self.written.text
    }

    /// How many cells the notebook has.
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// A cell's kind and source.
    pub fn cell(&self, i: usize) -> Option<(CellType, &str)> {
        self.cells
            .get(i)
            .map(|c| (c.cell.kind, c.cell.source.as_str()))
    }

    /// A cell's identifier (nbformat 4.5 and later).
    pub fn cell_id(&self, i: usize) -> Option<&str> {
        self.cells.get(i)?.id.as_deref()
    }

    /// The notebook's metadata, as read.
    pub fn metadata(&self) -> &Map {
        &self.metadata
    }

    /// The cells' sources as one plain text, for search: each cell's
    /// source, a blank line between two.
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for (i, c) in self.cells.iter().enumerate() {
            if i > 0 {
                out.push_str("\n\n");
            }
            out.push_str(&c.cell.source);
        }
        out
    }

    fn cell_nodes(&self) -> &[Node] {
        self.root.get("cells").and_then(Node::items).unwrap_or(&[])
    }

    /// A text's cells, each with the notebook's cell it stands for (as a
    /// save would match them): where to show outputs.
    pub fn layout(&self, text: &str) -> Layout {
        let plan = self.plan(text);
        let lines = line_spans(text);
        let span = |r: &Range<usize>| byte_range(&lines, r, text.len());
        let mut cells = Vec::new();
        for item in &plan.items {
            match item {
                Item::Original { cells: cs, reads } => {
                    // a part read alike: its reading's cells, each with the
                    // notebook cell in the same place
                    for (t, rc) in reads.iter().enumerate() {
                        cells.push(TextCell {
                            kind: rc.cell.kind,
                            range: span(&rc.lines),
                            language: rc.fence_language.clone(),
                            notebook_cell: cs.get(t).copied(),
                        });
                    }
                }
                Item::Read { read, matched } => cells.push(TextCell {
                    kind: read.cell.kind,
                    range: span(&read.lines),
                    language: read.fence_language.clone(),
                    notebook_cell: *matched,
                }),
            }
        }
        Layout {
            header: span(&plan.reading.header),
            cells,
        }
    }

    /// Put a text back into the notebook. The unedited text gives the
    /// file's bytes; otherwise only what the text changed is written (see
    /// the module's documentation and DESIGN.md).
    pub fn with_text(&self, text: &str) -> Result<Saved, NotebookError> {
        if text == self.written.text {
            return Ok(Saved {
                notebook: self.clone(),
                changed: false,
                notes: Vec::new(),
                from: (0..self.cells.len()).map(Some).collect(),
            });
        }
        // the guard: the notebook's own text, read
        // in full, must give the file itself; if it does not, the reading
        // takes some of the notebook's cells for something else (a fault
        // of Panda's), and a save could drop or rewrite cells the person
        // never touched. Then nothing is written. (Cheap: an unchanged
        // text stops at the plan.)
        let own = self.put_back(&self.written.text);
        if !own.is_ok_and(|s| !s.changed) {
            return Err(NotebookError::Internal(
                "Panda reads this notebook's own text back as other cells than the file holds, so a save could lose cells; a fault of Panda's, to report".into(),
            ));
        }
        self.put_back(text)
    }

    /// `with_text` without its shortcut for the notebook's own text.
    fn put_back(&self, text: &str) -> Result<Saved, NotebookError> {
        let plan = self.plan(text);
        let mut notes = Vec::new();
        // the notebook's metadata
        let new_metadata = if plan.header_same {
            None
        } else if let Some(e) = &plan.reading.header_error {
            notes.push(format!(
                "The header could not be read ({e}); the notebook's metadata is left as it was."
            ));
            None
        } else {
            let mut base = self.base.reading.metadata.clone();
            let mut new = plan.reading.metadata.clone();
            drop_text_representation(&mut base);
            drop_text_representation(&mut new);
            let mut m = self.metadata.clone();
            let had_jupytext = py::get(&m, "jupytext").is_some();
            patch(&mut m, &base, &new);
            if !had_jupytext
                && matches!(py::get(&m, "jupytext"), Some(py::Val::Map(j)) if j.is_empty())
            {
                py::remove(&mut m, "jupytext");
            }
            (m != self.metadata).then_some(m)
        };
        // the cells
        let mut outs: Vec<Out> = Vec::new();
        for item in &plan.items {
            match item {
                Item::Original { cells, .. } => outs.extend(cells.iter().map(|&i| Out::Keep(i))),
                Item::Read {
                    read,
                    matched: Some(i),
                } => outs.push(self.compare(*i, &read.cell)),
                Item::Read {
                    read,
                    matched: None,
                } => {
                    let mut cell = read.cell.clone();
                    cell.metadata
                        .retain(|(k, _)| !meta::JUPYTEXT_CELL_METADATA.contains(&k.as_str()));
                    outs.push(Out::New(cell));
                }
            }
        }
        // no cell of the file dropped that the person did not remove
        self.misread_loss(&outs, text)?;
        self.joined_loss(&outs, text, &plan.reading)?;
        let unchanged_cells = outs.len() == self.cells.len()
            && outs
                .iter()
                .enumerate()
                .all(|(k, o)| matches!(o, Out::Keep(i) if *i == k));
        if unchanged_cells && new_metadata.is_none() {
            return Ok(Saved {
                notebook: self.clone(),
                changed: false,
                notes,
                from: (0..self.cells.len()).map(Some).collect(),
            });
        }
        let from = outs
            .iter()
            .map(|o| match o {
                Out::Keep(i) | Out::Changed { index: i, .. } => Some(*i),
                Out::New(_) => None,
            })
            .collect();
        let bytes = self.splice(&outs, new_metadata.as_ref(), unchanged_cells)?;
        let notebook = Notebook::read(bytes).map_err(|e| NotebookError::Internal(e.to_string()))?;
        // what was meant is what the new file holds
        let expected: Vec<(CellType, &str)> = outs
            .iter()
            .map(|o| match o {
                Out::Keep(i) => (
                    self.cells[*i].cell.kind,
                    self.cells[*i].cell.source.as_str(),
                ),
                Out::Changed { index, source, .. } => (
                    self.cells[*index].cell.kind,
                    source.as_deref().unwrap_or(&self.cells[*index].cell.source),
                ),
                Out::New(c) => (c.kind, c.source.as_str()),
            })
            .collect();
        let got: Vec<(CellType, &str)> = notebook
            .cells
            .iter()
            .map(|c| (c.cell.kind, c.cell.source.as_str()))
            .collect();
        if expected != got {
            return Err(NotebookError::Internal(
                "the cells written are not the text's".into(),
            ));
        }
        // Every cell the save writes, shown in the
        // written notebook's own text and read again, must be what was
        // written (its kind and source): else the text the person sees next
        // is not what the file holds, and the next save puts back something
        // they never typed (a fence written into a cell, one more each
        // save). The new notebook has read its own text already (`base`).
        for (k, o) in outs.iter().enumerate() {
            // (a cell whose metadata only changed keeps its source's bytes:
            // a `\r` in it is read as a line break, as before)
            if !matches!(
                o,
                Out::New(_)
                    | Out::Changed {
                        source: Some(_),
                        ..
                    }
            ) {
                continue;
            }
            if !notebook.reads_back(k) {
                let c = &notebook.cells[k].cell;
                return Err(NotebookError::ReadsBack {
                    cell: k,
                    line: first_line(&c.source),
                });
            }
        }
        let changed = notebook.bytes != self.bytes;
        Ok(Saved {
            notebook,
            changed,
            notes,
            from,
        })
    }

    /// Whether cell `k` reads back from the notebook's own text as itself
    /// (its kind and source): in its place when the reading sees it one to
    /// one, else its own lines read alone under the header (a neighbour
    /// whose lines the reading runs on into it is not its fault: a run kept
    /// whole).
    fn reads_back(&self, k: usize) -> bool {
        let want = &self.cells[k].cell;
        let same = |c: &Cell| c.kind == want.kind && c.source == want.source;
        if let Some(c) = &self.base.own[k] {
            return same(c);
        }
        let Some((_, range)) = self.written.chunks.iter().find(|(i, _)| *i == k) else {
            return false;
        };
        let spans = &self.base.lines;
        let at = |l: usize| spans.get(l).map_or(self.written.text.len(), |s| s.0);
        let text = &self.written.text;
        let alone = format!(
            "{}{}\n",
            &text[..at(self.written.header.end)],
            &text[at(range.start)..spans.get(range.end - 1).map_or(text.len(), |s| s.1)]
        );
        let r = jupytext::read(&alone, Some(&self.metadata));
        r.cells.len() == 1 && same(&r.cells[0].cell)
    }

    /// A run of the file's cells that the reading of
    /// the notebook's own text does not see one by one (an unclosed `'''`
    /// or a fence opened in a cell reads the cells after it as part of it)
    /// is put back cell by cell only while its part of the text is
    /// unchanged (rule 2). Edited, its text is put back as the reading
    /// shows it: the cells the reading merged into others would be left
    /// out, with their outputs, and lines of one cell written into another.
    /// So, in a notebook that has such a run: a cell the save rewrites (more
    /// than the blank lines and spaces at its ends) must have been edited (a line of it gone, or one typed in it or at its
    /// ends); and when the save does not keep a run as it is, a cell it
    /// leaves out, in the run or not (an edit inside a run may make it take
    /// more cells), must have been removed: its own lines gone, nothing
    /// typed in their place (or be blank, with no outputs). Otherwise nothing is written. A notebook
    /// without such a run is not looked at, nor are the cells left out of a
    /// save that keeps every run as it is: removing cells, Jupytext's
    /// matching, and a fence typed and left open (the server's long pause)
    /// as before: [`Notebook::joined_loss`] looks at those, in every
    /// notebook.
    fn misread_loss(&self, outs: &[Out], text: &str) -> Result<(), NotebookError> {
        let runs: Vec<usize> = (0..self.base.blocks.len())
            .filter(|&b| !self.read_alike(b))
            .collect();
        if runs.is_empty() {
            return Ok(());
        }
        // what the plan does with each cell of the file: `None` left out,
        // `Some(true)` written with another source (not only blank lines
        // and spaces at its ends: the reading gives a cell the blank lines
        // after it as its neighbour's markers say) or metadata
        let mut fate: Vec<Option<bool>> = vec![None; self.cells.len()];
        for o in outs {
            match o {
                Out::Keep(i) => fate[*i] = Some(false),
                Out::Changed {
                    index,
                    source,
                    metadata,
                } => {
                    let was = self.cells[*index].cell.source.trim();
                    fate[*index] = Some(
                        metadata.is_some() || source.as_ref().is_some_and(|s| s.trim() != was),
                    );
                }
                Out::New(_) => {}
            }
        }
        let chunks = &self.written.chunks;
        let disturbed = runs.iter().any(|&b| {
            self.base.blocks[b]
                .1
                .clone()
                .any(|c| fate[chunks[c].0] != Some(false))
        });
        // (chunk, left out)
        let doubtful: Vec<(usize, bool)> = chunks
            .iter()
            .enumerate()
            .filter_map(|(c, (i, _))| match fate[*i] {
                None if disturbed => Some((c, true)),
                Some(true) => Some((c, false)),
                _ => None,
            })
            .collect();
        if doubtful.is_empty() {
            return Ok(());
        }
        // the run the person is told of: the one nearest the cell
        let near = |c: usize| {
            let far = |b: &usize| {
                let cs = &self.base.blocks[*b].1;
                cs.start.saturating_sub(c) + c.saturating_sub(cs.end.saturating_sub(1))
            };
            self.misread(*runs.iter().min_by_key(|b| far(b)).unwrap_or(&runs[0]))
        };
        // which of the notebook's own text's lines are still in the text
        let old_text = &self.written.text;
        let old: Vec<&str> = self
            .base
            .lines
            .iter()
            .map(|&(a, b)| &old_text[a..b])
            .collect();
        let new: Vec<&str> = line_spans(text).iter().map(|&(a, b)| &text[a..b]).collect();
        let deadline = Instant::now() + Duration::from_millis(500);
        let ops = capture_diff_slices_deadline(Algorithm::Myers, &old, &new, Some(deadline));
        // (a diff cut short says lines changed that may not have: refused)
        if Instant::now() >= deadline {
            return Err(near(doubtful[0].0));
        }
        // (each line of the notebook's own text: still there, or replaced
        // by other lines; and where new lines came in)
        let mut still = vec![false; old.len()];
        let mut replaced = vec![false; old.len()];
        let mut inserted = vec![false; old.len() + 1];
        for op in ops {
            match op {
                DiffOp::Equal { old_index, len, .. } => {
                    still[old_index..old_index + len].fill(true);
                }
                DiffOp::Replace {
                    old_index, old_len, ..
                } => {
                    replaced[old_index..old_index + old_len].fill(true);
                    inserted[old_index] = true;
                }
                DiffOp::Insert { old_index, .. } => inserted[old_index] = true,
                DiffOp::Delete { .. } => {}
            }
        }
        let in_run = |c: usize| runs.iter().any(|&b| self.base.blocks[b].1.contains(&c));
        let new_source = |i: usize| {
            outs.iter().find_map(|o| match o {
                Out::Changed {
                    index,
                    source: Some(s),
                    ..
                } if *index == i => Some(s.as_str()),
                _ => None,
            })
        };
        let keeps_its_lines = |i: usize, lines: &Range<usize>, still: &[bool]| {
            let Some(src) = new_source(i) else {
                return true;
            };
            // (a Markdown cell written bare has as many lines as its
            // source, a marker on its first line its own)
            let cell = &self.cells[i].cell;
            let wrapped = lines.len() >= 2
                && match cell.kind {
                    CellType::Markdown => {
                        let n = py::splitlines(&cell.source).len()
                            + usize::from(cell.source.ends_with('\n'));
                        lines.len() >= n.max(1) + 2
                    }
                    _ => true,
                };
            let inner = if wrapped {
                lines.start + 1..lines.end - 1
            } else {
                lines.clone()
            };
            // (in order: a subsequence of the new source's lines)
            let mut have = py::splitlines(src).into_iter();
            inner
                .filter(|&l| still[l] && !py::is_blank(old[l]))
                .all(|l| have.any(|h| h == old[l]))
        };
        for (c, left_out) in doubtful {
            let (i, lines) = &chunks[c];
            let blank = self.cells[*i].cell.source.trim().is_empty()
                && self.outputs(*i).is_none_or(|o| o.outputs.is_empty());
            let ok = if left_out && blank {
                // a blank cell with no outputs holds nothing to lose (the
                // reading takes blank cells for the blank lines between
                // others)
                true
            } else if left_out {
                // the cell's own lines (inside its fence or markers, not
                // blank; all of them for a cell with none) are all gone,
                // and nothing was typed in their place (the new lines
                // would be read into another cell)
                let wrapped = lines.len() >= 2
                    && (self.cells[*i].cell.kind == CellType::Code
                        || old[lines.start].starts_with("<!-- #"));
                let inner = if wrapped {
                    lines.start + 1..lines.end - 1
                } else {
                    lines.clone()
                };
                let mut own: Vec<usize> =
                    inner.filter(|&l| !py::strip(old[l]).is_empty()).collect();
                if own.is_empty() {
                    own = lines.clone().collect();
                }
                own.iter().all(|&l| !still[l])
                    && !lines.clone().any(|l| replaced[l])
                    && !(lines.start + 1..lines.end).any(|l| inserted[l])
            } else {
                // a line of it gone, or one typed in it or at its ends
                (lines.clone().any(|l| !still[l]) || (lines.start..=lines.end).any(|l| inserted[l]))
                    // and, in a run, every line of it the edit left is
                    // still its own (an edit inside a cell holding
                    // its own closing marker split it, the lines after
                    // the marker written into a new cell)
                    && (!in_run(c) || keeps_its_lines(*i, lines, &still))
            };
            if !ok {
                return Err(near(c));
            }
        }
        Ok(())
    }

    /// In every notebook: a cell the save
    /// leaves out must have been touched by the edit: a line of it gone or
    /// changed, or one of the lines between it and its neighbours (the
    /// person removing a cell, or joining two by removing what separates
    /// them). A cell the edit did not reach is left out for one of two
    /// reasons. Either the reading runs a neighbour on into it: something
    /// the edit left open (a fence whose opening line was removed, so that
    /// a later fence opens one instead; a fence typed and not yet closed)
    /// reads it as part of that neighbour, and the save would drop it with
    /// its identifier, metadata and outputs: then nothing is written. Or
    /// the reading still sees its lines as a cell of their own, of its
    /// kind, with no line of another cell, and only Jupytext's matching
    /// (rule 3) gave that cell to another of the file's cells, a twin of
    /// the same text (two cells `> quote`, the second
    /// edited): its text is saved, as Jupytext's `--update` saves it, and
    /// that is not refused. A blank cell with no outputs may go (it holds
    /// nothing: rule 9's exception).
    fn joined_loss(
        &self,
        outs: &[Out],
        text: &str,
        reading: &Reading,
    ) -> Result<(), NotebookError> {
        let mut kept = vec![false; self.cells.len()];
        for o in outs {
            if let Out::Keep(i) | Out::Changed { index: i, .. } = o {
                kept[*i] = true;
            }
        }
        let chunks = &self.written.chunks;
        let left: Vec<usize> = (0..chunks.len())
            .filter(|&c| {
                let i = chunks[c].0;
                !kept[i]
                    && !(self.cells[i].cell.source.trim().is_empty()
                        && self.outputs(i).is_none_or(|o| o.outputs.is_empty()))
            })
            .collect();
        // the cells it rewrites: another source than the file's, not
        // only blank lines and spaces at its ends (which the reading gives
        // a cell as its neighbours' markers say)
        let rewritten: Vec<usize> = (0..chunks.len())
            .filter(|&c| {
                let i = chunks[c].0;
                outs.iter().any(|o| {
                    matches!(o, Out::Changed { index, source: Some(src), .. }
                        if *index == i && src.trim() != self.cells[i].cell.source.trim())
                })
            })
            .collect();
        let Some(&first) = left.first().or(rewritten.first()) else {
            return Ok(());
        };
        let joined = |c: usize| {
            let i = chunks[c].0;
            NotebookError::Joined {
                cell: i,
                line: first_line(&self.cells[i].cell.source),
            }
        };
        // which lines of the notebook's own text the edit removed or
        // replaced (a line diff, rule 9's)
        let old_text = &self.written.text;
        let old: Vec<&str> = self
            .base
            .lines
            .iter()
            .map(|&(a, b)| &old_text[a..b])
            .collect();
        let new: Vec<&str> = line_spans(text).iter().map(|&(a, b)| &text[a..b]).collect();
        let deadline = Instant::now() + Duration::from_millis(500);
        let ops = capture_diff_slices_deadline(Algorithm::Myers, &old, &new, Some(deadline));
        // (a diff cut short says lines changed that may not have: refused)
        if Instant::now() >= deadline {
            return Err(joined(first));
        }
        let mut gone = vec![false; old.len()];
        let mut inserted = vec![false; old.len() + 1];
        // (where each line of the edited text was in the notebook's own
        // text, for a line the edit left)
        let mut was: Vec<Option<usize>> = vec![None; new.len()];
        let mut now: Vec<Option<usize>> = vec![None; old.len()];
        for op in ops {
            match op {
                DiffOp::Delete {
                    old_index, old_len, ..
                }
                | DiffOp::Replace {
                    old_index, old_len, ..
                } => gone[old_index..old_index + old_len].fill(true),
                DiffOp::Equal {
                    old_index,
                    new_index,
                    len,
                } => {
                    for k in 0..len {
                        was[new_index + k] = Some(old_index + k);
                        now[old_index + k] = Some(new_index + k);
                    }
                }
                DiffOp::Insert { old_index, .. } => inserted[old_index] = true,
            }
        }
        // the cell's lines and those between it and its neighbours
        let span = |c: usize| {
            let from = if c == 0 {
                chunks[c].1.start
            } else {
                chunks[c - 1].1.end
            };
            let to = chunks
                .get(c + 1)
                .map_or(old.len(), |n| n.1.start)
                .min(old.len());
            from..to
        };
        // a cell rewritten must have been reached by the edit: a line
        // of it or around it removed or changed, or one typed there
        // (a cell removed whole, every line of it that is not blank gone)
        let removed = |c: usize| {
            chunks[c]
                .1
                .clone()
                .all(|l| l >= old.len() || gone[l] || py::is_blank(old[l]))
        };
        for &c in &rewritten {
            // with the cells removed next to it: what separated it from its
            // neighbours then (a cell removed between two Markdown cells
            // joins them, as the text shows)
            let (mut a, mut b) = (c, c);
            while a > 0 && removed(a - 1) {
                a -= 1;
            }
            while b + 1 < chunks.len() && removed(b + 1) {
                b += 1;
            }
            let r = span(a).start..span(b).end;
            if !gone[r.clone()].iter().any(|&g| g) && !inserted[r.start..=r.end].iter().any(|&t| t)
            {
                let i = chunks[c].0;
                return Err(NotebookError::Rewritten {
                    cell: i,
                    line: first_line(&self.cells[i].cell.source),
                });
            }
        }
        for c in left {
            let r = span(c);
            let (from, to) = (r.start, r.end);
            if gone[from..to].iter().any(|&g| g) {
                continue;
            }
            // read as a cell of its own still: the reading's cell that holds
            // its first line that is not blank has its kind and only lines
            // of its own (or the blank ones around it)
            let lines = &chunks[c].1;
            let first = lines
                .clone()
                .find(|&l| !py::is_blank(old[l]))
                .unwrap_or(lines.start);
            let own = now
                .get(first)
                .copied()
                .flatten()
                .and_then(|n| reading.cells.iter().find(|r| r.lines.contains(&n)));
            let alone = own.is_some_and(|r| {
                r.cell.kind == self.cells[chunks[c].0].cell.kind
                    && r.lines
                        .clone()
                        .all(|n| was[n].is_some_and(|o| (from..to).contains(&o)))
            });
            if !alone {
                return Err(joined(c));
            }
        }
        Ok(())
    }

    /// Whether a block of the notebook's own text is one cell of the file
    /// read as itself (the same lines, kind and source).
    fn read_alike(&self, block: usize) -> bool {
        let (qs, cs) = &self.base.blocks[block];
        if qs.len() != 1 || cs.len() != 1 {
            return false;
        }
        let i = self.written.chunks[cs.start].0;
        self.base
            .own
            .get(i)
            .and_then(Option::as_ref)
            .is_some_and(|c| c.source == self.cells[i].cell.source)
    }

    /// The refusal for a run of cells the reading does not see one by one.
    fn misread(&self, block: usize) -> NotebookError {
        let (qs, cs) = &self.base.blocks[block];
        let first = self.written.chunks[cs.start].0;
        let last = self.written.chunks[cs.end - 1].0;
        let line = first_line(&self.cells[first].cell.source);
        NotebookError::Misread {
            first,
            last,
            read_as: qs.len(),
            line,
        }
    }

    /// A text cell matched to notebook cell `i`: what of it changed,
    /// compared with how the notebook's own text reads (so that what is
    /// only read differently is not written).
    fn compare(&self, i: usize, read: &Cell) -> Out {
        let orig = &self.cells[i].cell;
        let base_cell = self.base.own.get(i).cloned().flatten();
        let base_source = base_cell
            .as_ref()
            .map_or(orig.source.as_str(), |c| c.source.as_str());
        let source = (read.source != base_source).then(|| read.source.clone());
        let base_meta = match &base_cell {
            Some(c) => visible(&c.metadata),
            None => {
                let opts = jupytext::Options::of(&self.metadata);
                visible(&meta::filter_metadata(
                    &orig.metadata,
                    &opts.cell_metadata_filter,
                    &meta::ignore_cell_metadata(),
                ))
            }
        };
        let new_meta = visible(&read.metadata);
        let metadata = if py::Val::Map(base_meta.clone()) == py::Val::Map(new_meta.clone()) {
            None
        } else {
            let mut m = orig.metadata.clone();
            patch(&mut m, &base_meta, &new_meta);
            (py::Val::Map(m.clone()) != py::Val::Map(orig.metadata.clone())).then_some(m)
        };
        if source.is_none() && metadata.is_none() {
            Out::Keep(i)
        } else {
            Out::Changed {
                index: i,
                source,
                metadata,
            }
        }
    }

    /// Read a text against the notebook: which parts are unchanged and
    /// read alike, and which text cells stand for which notebook cells.
    fn plan(&self, text: &str) -> Plan {
        let reading = jupytext::read(text, Some(&self.metadata));
        let new_lines = line_spans(text);
        let old_text = &self.written.text;
        let old: Vec<&str> = self
            .base
            .lines
            .iter()
            .map(|&(a, b)| &old_text[a..b])
            .collect();
        let new: Vec<&str> = new_lines.iter().map(|&(a, b)| &text[a..b]).collect();
        let header_same = self.base.header_end <= new.len()
            && old[..self.base.header_end] == new[..self.base.header_end];
        // the new reading's cells that are the old reading's, unchanged:
        // the two readings' cells compared by their text, in order (cells,
        // not lines: a line diff may pair a fence or a blank line with the
        // wrong one)
        let cell_text =
            |t: &'_ str, spans: &[(usize, usize)], r: &Range<usize>| -> (usize, usize) {
                let _ = t;
                let a = spans.get(r.start).map_or(0, |l| l.0);
                let b = if r.end == 0 {
                    a
                } else {
                    spans.get(r.end - 1).map_or(a, |l| l.1)
                };
                (a, b.max(a))
            };
        let olds: Vec<&str> = self
            .base
            .reading
            .cells
            .iter()
            .map(|c| {
                let (a, b) = cell_text(old_text, &self.base.lines, &c.lines);
                &old_text[a..b]
            })
            .collect();
        let news: Vec<&str> = reading
            .cells
            .iter()
            .map(|c| {
                let (a, b) = cell_text(text, &new_lines, &c.lines);
                &text[a..b]
            })
            .collect();
        let mut same_as: Vec<Option<usize>> = vec![None; news.len()];
        let deadline = Instant::now() + Duration::from_millis(500);
        for op in capture_diff_slices_deadline(Algorithm::Myers, &olds, &news, Some(deadline)) {
            if let DiffOp::Equal {
                old_index,
                new_index,
                len,
            } = op
            {
                for k in 0..len {
                    same_as[new_index + k] = Some(old_index + k);
                }
            }
        }
        let mut items: Vec<Item> = Vec::new();
        // the first cell kept in the header
        if self.written.first_cell_in_header {
            if header_same {
                items.push(Item::Original {
                    cells: vec![0],
                    reads: Vec::new(),
                });
            } else if let Some(fm) = &reading.front_matter {
                items.push(Item::Read {
                    read: fm.clone(),
                    matched: None,
                });
            }
        } else if let Some(fm) = &reading.front_matter {
            items.push(Item::Read {
                read: fm.clone(),
                matched: None,
            });
        }
        let mut j = 0;
        while j < reading.cells.len() {
            if let Some(k) = same_as[j] {
                let b = self.base.block_of[k];
                let (qs, cs) = &self.base.blocks[b];
                let n = qs.len();
                let whole = k == qs.start
                    && (0..n).all(|t| same_as.get(j + t).copied().flatten() == Some(qs.start + t));
                if whole {
                    let cells: Vec<usize> = cs.clone().map(|c| self.written.chunks[c].0).collect();
                    let reads = reading.cells[j..j + n].to_vec();
                    items.push(Item::Original { cells, reads });
                    j += n;
                    continue;
                }
            }
            items.push(Item::Read {
                read: reading.cells[j].clone(),
                matched: None,
            });
            j += 1;
        }
        // Jupytext's matching (`combine.py`) for the rest
        self.match_cells(&mut items);
        Plan {
            reading,
            items,
            header_same,
        }
    }

    /// `map_outputs_to_inputs`, with the cells kept whole already matched
    /// (rule 0, Panda's: an unchanged part of the text is its own cells).
    fn match_cells(&self, items: &mut [Item]) {
        let n_out = self.cells.len();
        let mut used = vec![false; n_out];
        for it in items.iter() {
            if let Item::Original { cells, .. } = it {
                for &i in cells {
                    used[i] = true;
                }
            }
        }
        let outs: Vec<(CellType, String, &str)> = self
            .cells
            .iter()
            .map(|c| {
                (
                    c.cell.kind,
                    black_invariant(&c.cell.source),
                    c.cell.source.as_str(),
                )
            })
            .collect();
        let ins: Vec<Option<(CellType, String, String)>> = items
            .iter()
            .map(|it| match it {
                Item::Read { read, .. } => Some((
                    read.cell.kind,
                    black_invariant(&read.cell.source),
                    read.cell.source.clone(),
                )),
                Item::Original { .. } => None,
            })
            .collect();
        let mut map: Vec<Option<usize>> = vec![None; items.len()];
        // rule 1: same type and content, in increasing order per type
        let mut first: HashMap<CellType, usize> = HashMap::new();
        for (k, it) in items.iter().enumerate() {
            match (it, &ins[k]) {
                (Item::Original { cells, .. }, _) => {
                    for &i in cells {
                        let f = first.entry(self.cells[i].cell.kind).or_insert(0);
                        *f = (*f).max(i + 1);
                    }
                }
                (_, Some((kind, inv, _))) => {
                    let from = first.get(kind).copied().unwrap_or(0);
                    for (jj, (okind, oinv, _)) in outs.iter().enumerate().skip(from) {
                        if !used[jj] && okind == kind && oinv == inv {
                            map[k] = Some(jj);
                            used[jj] = true;
                            first.insert(*kind, jj + 1);
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        // rules 2 and 3: unused cells by content, then as an end part
        for endswith in [false, true] {
            if used.iter().all(|u| *u) {
                break;
            }
            for k in 0..items.len() {
                let Some((kind, inv, _)) = &ins[k] else {
                    continue;
                };
                if map[k].is_some() {
                    continue;
                }
                for jj in 0..n_out {
                    if used[jj] || outs[jj].0 != *kind {
                        continue;
                    }
                    let same = if endswith && !inv.is_empty() {
                        outs[jj].1.ends_with(inv.as_str())
                    } else {
                        outs[jj].1 == *inv
                    };
                    if same {
                        map[k] = Some(jj);
                        used[jj] = true;
                        break;
                    }
                }
            }
        }
        // rule 4: by increasing index, for cells that are not empty
        if !used.iter().all(|u| *u) {
            let mut prev: isize = -1;
            for k in 0..items.len() {
                if let Item::Original { cells, .. } = &items[k] {
                    if let Some(&last) = cells.last() {
                        prev = last as isize;
                    }
                    continue;
                }
                if let Some(m) = map[k] {
                    prev = m as isize;
                    continue;
                }
                let jj = (prev + 1) as usize;
                if jj >= n_out || used[jj] {
                    continue;
                }
                let Some((kind, _, src)) = &ins[k] else {
                    continue;
                };
                if outs[jj].0 == *kind && !py::strip(src).is_empty() {
                    map[k] = Some(jj);
                    used[jj] = true;
                    prev = jj as isize;
                }
            }
        }
        for (k, it) in items.iter_mut().enumerate() {
            if let Item::Read { matched, .. } = it {
                *matched = map[k];
            }
        }
    }

    // -------------------------------------------------------- splicing

    /// The file's bytes with the cells and metadata given: what did not
    /// change is copied.
    fn splice(
        &self,
        outs: &[Out],
        metadata: Option<&Map>,
        cells_same: bool,
    ) -> Result<Vec<u8>, NotebookError> {
        let b = &self.bytes;
        let st = &self.style;
        // (start, end, new bytes; none: the cells, written in place)
        let mut edits: Vec<(usize, usize, Option<Vec<u8>>)> = Vec::new();
        if let Some(m) = metadata {
            let node = self
                .root
                .get("metadata")
                .ok_or_else(|| NotebookError::Internal("no metadata".into()))?;
            let s = splice_map(b, node, &self.metadata, m, st);
            edits.push((node.start, node.end, Some(s.into_bytes())));
        }
        let arr = self
            .root
            .get("cells")
            .ok_or_else(|| NotebookError::Internal("no cells".into()))?;
        if !cells_same {
            edits.push((arr.start, arr.end, None));
        }
        edits.sort_by_key(|e| e.0);
        let mut out = Vec::with_capacity(b.len() + 1024);
        let mut at = 0;
        for (s, e, new) in edits {
            out.extend_from_slice(&b[at..s]);
            match new {
                Some(new) => out.extend_from_slice(&new),
                None => self.cells_bytes(arr, outs, &mut out),
            }
            at = e;
        }
        out.extend_from_slice(&b[at..]);
        Ok(out)
    }

    /// The cells array, written into `s`: kept cells and the spacing
    /// between cells that were neighbours copied, others written.
    fn cells_bytes(&self, arr: &Node, outs: &[Out], s: &mut Vec<u8>) {
        let b = &self.bytes;
        let st = &self.style;
        let nodes = self.cell_nodes();
        let arr_indent = json::line_indent(
            b,
            self.root.member("cells").map_or(arr.start, |m| m.key_start),
        );
        let (open, close, default_sep, cell_indent) = match nodes.first() {
            Some(first) => {
                let open = String::from_utf8_lossy(&b[arr.start + 1..first.start]).into_owned();
                let last = &nodes[nodes.len() - 1];
                let close = String::from_utf8_lossy(&b[last.end..arr.end - 1]).into_owned();
                let sep = match nodes.get(1) {
                    Some(second) => {
                        String::from_utf8_lossy(&b[first.end..second.start]).into_owned()
                    }
                    None => format!(",{}", open),
                };
                let ind = json::line_indent(b, first.start);
                (open, close, sep, ind)
            }
            None => (
                st.open(&arr_indent),
                st.close(&arr_indent),
                st.sep(&arr_indent),
                st.inner(&arr_indent),
            ),
        };
        let mut ids: Vec<String> = self.cells.iter().filter_map(|c| c.id.clone()).collect();
        let with_ids = self.minor >= 5 || !ids.is_empty();
        s.push(b'[');
        if !outs.is_empty() {
            s.extend_from_slice(open.as_bytes());
        }
        let mut prev: Option<usize> = None;
        for (k, o) in outs.iter().enumerate() {
            let this = match o {
                Out::Keep(i) | Out::Changed { index: i, .. } => Some(*i),
                Out::New(_) => None,
            };
            if k > 0 {
                match (prev, this) {
                    (Some(p), Some(t)) if t == p + 1 => {
                        s.extend_from_slice(&b[nodes[p].end..nodes[t].start]);
                    }
                    _ => s.extend_from_slice(default_sep.as_bytes()),
                }
            }
            match o {
                Out::Keep(i) => s.extend_from_slice(&b[nodes[*i].start..nodes[*i].end]),
                Out::Changed {
                    index,
                    source,
                    metadata,
                } => {
                    s.extend_from_slice(
                        self.patched_cell(*index, source.as_deref(), metadata.as_ref())
                            .as_bytes(),
                    );
                }
                Out::New(c) => {
                    let id = with_ids.then(|| new_id(&mut ids));
                    s.extend_from_slice(self.new_cell(c, id, &cell_indent).as_bytes());
                }
            }
            prev = this;
        }
        if !outs.is_empty() {
            s.extend_from_slice(close.as_bytes());
        }
        s.push(b']');
    }

    /// Cell `i`'s bytes with its source and metadata replaced, in its
    /// own style.
    fn patched_cell(&self, i: usize, source: Option<&str>, metadata: Option<&Map>) -> String {
        let b = &self.bytes;
        let node = &self.cell_nodes()[i];
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        if let Some(src) = source
            && let Some(sn) = node.get("source")
        {
            edits.push((sn.start, sn.end, self.source_value(sn, src)));
        }
        if let Some(m) = metadata
            && let Some(mn) = node.get("metadata")
        {
            edits.push((
                mn.start,
                mn.end,
                splice_map(b, mn, &self.cells[i].cell.metadata, m, &self.style),
            ));
        }
        edits.sort_by_key(|e| e.0);
        let mut s = String::new();
        let mut at = node.start;
        for (st, en, new) in edits {
            s.push_str(&String::from_utf8_lossy(&b[at..st]));
            s.push_str(&new);
            at = en;
        }
        s.push_str(&String::from_utf8_lossy(&b[at..node.end]));
        s
    }

    /// A source written as `old` was: one string, or a list of lines with
    /// its own spacing.
    fn source_value(&self, old: &Node, src: &str) -> String {
        let b = &self.bytes;
        let st = &self.style;
        let mut s = String::new();
        let Some(items) = old.items() else {
            py::json_string(&mut s, src, st.ascii);
            return s;
        };
        let lines = py::splitlines_keepends(src);
        if lines.is_empty() {
            return "[]".into();
        }
        let indent = json::line_indent(b, old.start);
        let (open, sep, close) = match items.first() {
            Some(first) => {
                let open = String::from_utf8_lossy(&b[old.start + 1..first.start]).into_owned();
                let last = &items[items.len() - 1];
                let close = String::from_utf8_lossy(&b[last.end..old.end - 1]).into_owned();
                let sep = match items.get(1) {
                    Some(second) => {
                        String::from_utf8_lossy(&b[first.end..second.start]).into_owned()
                    }
                    None if open.contains('\n') => format!(",{open}"),
                    None => st.comma.clone(),
                };
                (open, sep, close)
            }
            None => (st.open(&indent), st.sep(&indent), st.close(&indent)),
        };
        s.push('[');
        s.push_str(&open);
        for (k, l) in lines.iter().enumerate() {
            if k > 0 {
                s.push_str(&sep);
            }
            py::json_string(&mut s, l, st.ascii);
        }
        s.push_str(&close);
        s.push(']');
        s
    }

    /// A new cell, written like the notebook's cells: their keys' order,
    /// their source's form.
    fn new_cell(&self, c: &Cell, id: Option<String>, indent: &str) -> String {
        let b = &self.bytes;
        let nodes = self.cell_nodes();
        let template = nodes
            .iter()
            .zip(&self.cells)
            .find(|(_, fc)| fc.cell.kind == c.kind)
            .or_else(|| nodes.iter().zip(&self.cells).next())
            .map(|(n, _)| n);
        let mut keys: Vec<String> = template
            .and_then(Node::members)
            .map(|ms| ms.iter().map(|m| m.key.clone()).collect())
            .unwrap_or_default();
        let mut wanted: Vec<&str> = vec!["cell_type", "metadata", "source"];
        if c.kind == CellType::Code {
            wanted.extend(["execution_count", "outputs"]);
        }
        if id.is_some() {
            wanted.push("id");
        }
        keys.retain(|k| wanted.contains(&k.as_str()));
        for w in &wanted {
            if !keys.iter().any(|k| k == w) {
                // where sorting puts it, as nbformat writes
                let pos = keys
                    .iter()
                    .position(|k| k.as_str() > *w)
                    .unwrap_or(keys.len());
                keys.insert(pos, w.to_string());
            }
        }
        let as_list = template
            .and_then(|t| t.get("source"))
            .is_none_or(|s| s.items().is_some());
        let mut m: Map = Vec::new();
        for k in keys {
            let v = match k.as_str() {
                "cell_type" => py::Val::Str(c.kind.name().into()),
                "metadata" => py::Val::Map(c.metadata.clone()),
                "source" if as_list => py::Val::List(
                    py::splitlines_keepends(&c.source)
                        .into_iter()
                        .map(|l| py::Val::Str(l.into()))
                        .collect(),
                ),
                "source" => py::Val::Str(c.source.clone()),
                "execution_count" => py::Val::Null,
                "outputs" => py::Val::List(Vec::new()),
                "id" => py::Val::Str(id.clone().unwrap_or_default()),
                _ => continue,
            };
            m.push((k, v));
        }
        let _ = b;
        let mut s = String::new();
        json::write_val(&mut s, &py::Val::Map(m), indent, &self.style);
        s
    }

    // -------------------------------------------------------- outputs

    /// A code cell's execution count and outputs, to show (never to run).
    pub fn outputs(&self, cell: usize) -> Option<Outputs> {
        let node = self.cell_nodes().get(cell)?;
        if self.cells[cell].cell.kind != CellType::Code {
            return None;
        }
        Some(outputs::outputs_of(&self.bytes, node))
    }

    /// The bytes of an output's image (`mime` one of the image types), its
    /// base64 decoded now: `None` if it is not there, not valid, or larger
    /// than [`IMAGE_MAX`]. With `mime` [`FIGURE`], the figure's JSON as
    /// the file holds it (an object within [`FIGURE_MAX`]).
    pub fn image(&self, cell: usize, output: usize, mime: &str) -> Option<Vec<u8>> {
        let node = self.cell_nodes().get(cell)?;
        outputs::image_of(&self.bytes, node, output, mime)
    }

    /// What a live opening of the code cell `cell` hands its frame (DESIGN,
    /// "Live outputs"), when the cell has an output with the hash `hash`
    /// that brings its own scripts: `None` otherwise. Its size is checked
    /// by the caller against [`outputs::LIVE_MAX`]. Asked only for a
    /// trusted library (the server's gate).
    pub fn live(&self, cell: usize, hash: &str) -> Option<outputs::Live> {
        let nodes = self.cell_nodes();
        let node = nodes.get(cell)?;
        if self.cells.get(cell)?.cell.kind != CellType::Code {
            return None;
        }
        fn items(n: &json::Node) -> &[json::Node] {
            n.get("outputs").and_then(json::Node::items).unwrap_or(&[])
        }
        let shown = outputs::outputs_of(&self.bytes, node);
        if !shown.outputs.iter().any(|o| o.hash == hash && o.scripts) {
            return None;
        }
        let mut live = outputs::Live::default();
        for (i, n) in nodes.iter().enumerate().take(cell) {
            if self
                .cells
                .get(i)
                .is_none_or(|c| c.cell.kind != CellType::Code)
            {
                continue;
            }
            for o in items(n) {
                if outputs::is_loader(&self.bytes, o)
                    && let Some(p) = outputs::live_part(&self.bytes, o)
                {
                    live.before.push(p);
                }
            }
        }
        live.outputs = items(node)
            .iter()
            .filter_map(|o| outputs::live_part(&self.bytes, o))
            .collect();
        Some(live)
    }

    /// The notebook with a code cell's outputs and execution count
    /// replaced (for running cells, later): `outputs` is a JSON list of
    /// nbformat outputs. Only those two values' bytes change.
    pub fn with_outputs(
        &self,
        cell: usize,
        outputs: &str,
        execution_count: Option<i64>,
    ) -> Result<Notebook, NotebookError> {
        let node = self.cell_nodes().get(cell).ok_or_else(|| {
            NotebookError::Request(format!("The notebook has no cell {}", cell + 1))
        })?;
        if self.cells[cell].cell.kind != CellType::Code {
            return Err(NotebookError::Request(format!(
                "Cell {} is not a code cell",
                cell + 1
            )));
        }
        let list = match json::loads(outputs) {
            Some(v @ py::Val::List(_)) => v,
            _ => {
                return Err(NotebookError::Request(
                    "The outputs are not a JSON list".into(),
                ));
            }
        };
        let count = execution_count.map_or(py::Val::Null, |n| py::Val::Int(n.to_string()));
        let b = &self.bytes;
        // unchanged members are copied (their value here is a stand-in)
        let mut members: Map = node
            .members()
            .unwrap_or(&[])
            .iter()
            .map(|m| (m.key.clone(), py::Val::Null))
            .collect();
        py::set(&mut members, "execution_count", count);
        py::set(&mut members, "outputs", list);
        let new_cell = splice_object(
            b,
            node,
            &members,
            &|k| k != "outputs" && k != "execution_count",
            &self.style,
        );
        let mut out = Vec::with_capacity(b.len() + new_cell.len());
        out.extend_from_slice(&b[..node.start]);
        out.extend_from_slice(new_cell.as_bytes());
        out.extend_from_slice(&b[node.end..]);
        Notebook::read(out).map_err(|e| NotebookError::Internal(e.to_string()))
    }
}

/// `black_invariant`: the source without what a formatter changes.
fn black_invariant(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, ' ' | '\t' | '\n' | ',' | '\'' | '"' | '(' | ')' | '\\'))
        .collect()
}

fn visible(m: &Map) -> Map {
    m.iter()
        .filter(|(k, _)| !meta::JUPYTEXT_CELL_METADATA.contains(&k.as_str()))
        .cloned()
        .collect()
}

fn drop_text_representation(m: &mut Map) {
    if let Some(py::Val::Map(j)) = py::get_mut(m, "jupytext") {
        py::remove(j, "text_representation");
    }
}

/// What changed from `base` to `new`, done to `target` (nested
/// dictionaries changed key by key, so that what the text does not show
/// stays).
fn patch(target: &mut Map, base: &Map, new: &Map) {
    let (ib, inew) = (py::Index::new(base), py::Index::new(new));
    let mut at: HashMap<String, usize> = target
        .iter()
        .enumerate()
        .map(|(i, (k, _))| (k.clone(), i))
        .collect();
    for (k, nv) in new {
        match (ib.get(k), nv) {
            (Some(bv), _) if bv == nv => {}
            (Some(py::Val::Map(bm)), py::Val::Map(nm))
                if matches!(at.get(k).map(|&i| &target[i].1), Some(py::Val::Map(_))) =>
            {
                if let py::Val::Map(t) = &mut target[at[k]].1 {
                    patch(t, bm, nm);
                }
            }
            _ => match at.get(k) {
                Some(&i) => target[i].1 = nv.clone(),
                None => {
                    at.insert(k.clone(), target.len());
                    target.push((k.clone(), nv.clone()));
                }
            },
        }
    }
    let gone: std::collections::HashSet<&str> = base
        .iter()
        .filter(|(k, _)| inew.get(k).is_none())
        .map(|(k, _)| k.as_str())
        .collect();
    if !gone.is_empty() {
        target.retain(|(k, _)| !gone.contains(k.as_str()));
    }
}

/// An object's bytes holding `new`'s members: a member `same` says is
/// unchanged is copied as it is (spacing included); others are written in
/// the file's style; removed ones go; new ones go last.
fn splice_object(
    b: &[u8],
    node: &Node,
    new: &Map,
    same: &dyn Fn(&str) -> bool,
    st: &Style,
) -> String {
    let members = node.members().unwrap_or(&[]);
    let indent = json::line_indent(b, node.start);
    let (open, sep, close, member_indent) = match members.first() {
        Some(first) => {
            let open = String::from_utf8_lossy(&b[node.start + 1..first.key_start]).into_owned();
            let last = &members[members.len() - 1];
            let close = String::from_utf8_lossy(&b[last.value.end..node.end - 1]).into_owned();
            let sep = match members.get(1) {
                Some(second) => {
                    String::from_utf8_lossy(&b[first.value.end..second.key_start]).into_owned()
                }
                None if open.contains('\n') => format!(",{open}"),
                None => st.comma.clone(),
            };
            (open, sep, close, json::line_indent(b, first.key_start))
        }
        None => (
            st.open(&indent),
            st.sep(&indent),
            st.close(&indent),
            st.inner(&indent),
        ),
    };
    let colon = match members.first() {
        Some(m) => String::from_utf8_lossy(&b[m.key_end..m.value.start]).into_owned(),
        None => st.colon.clone(),
    };
    let inew = py::Index::new(new);
    let had: std::collections::HashSet<&str> = members.iter().map(|m| m.key.as_str()).collect();
    let mut parts: Vec<String> = Vec::new();
    let mut seps: Vec<String> = Vec::new();
    let mut prev_kept: Option<usize> = None;
    for (idx, m) in members.iter().enumerate() {
        let Some(nv) = inew.get(&m.key) else {
            continue;
        };
        let text = if same(&m.key) {
            String::from_utf8_lossy(&b[m.key_start..m.value.end]).into_owned()
        } else {
            let mut s = String::from_utf8_lossy(&b[m.key_start..m.value.start]).into_owned();
            json::write_val(&mut s, nv, &member_indent, st);
            s
        };
        if !parts.is_empty() {
            seps.push(match prev_kept {
                Some(p) if p + 1 == idx => {
                    String::from_utf8_lossy(&b[members[p].value.end..m.key_start]).into_owned()
                }
                _ => sep.clone(),
            });
        }
        parts.push(text);
        prev_kept = Some(idx);
    }
    for (k, v) in new {
        if had.contains(k.as_str()) {
            continue;
        }
        let mut s = String::new();
        py::json_string(&mut s, k, st.ascii);
        s.push_str(&colon);
        json::write_val(&mut s, v, &member_indent, st);
        if !parts.is_empty() {
            seps.push(sep.clone());
        }
        parts.push(s);
    }
    let mut s = String::from("{");
    if parts.is_empty() {
        s.push('}');
        return s;
    }
    s.push_str(&open);
    for (k, p) in parts.iter().enumerate() {
        if k > 0 {
            s.push_str(&seps[k - 1]);
        }
        s.push_str(p);
    }
    s.push_str(&close);
    s.push('}');
    s
}

/// `splice_object` for a dictionary that was `old`.
fn splice_map(b: &[u8], node: &Node, old: &Map, new: &Map, st: &Style) -> String {
    let (io, inew) = (py::Index::new(old), py::Index::new(new));
    splice_object(b, node, new, &|k| io.get(k) == inew.get(k), st)
}

/// A new cell identifier, as nbformat makes them (eight hexadecimal
/// digits), not one of `ids`.
fn new_id(ids: &mut Vec<String>) -> String {
    loop {
        let mut r = [0u8; 4];
        if getrandom::fill(&mut r).is_err() {
            // no randomness: a counter, still unique
            r = (ids.len() as u32).to_be_bytes();
        }
        let id: String = r.iter().map(|x| format!("{x:02x}")).collect();
        if !ids.contains(&id) {
            ids.push(id.clone());
            return id;
        }
    }
}

fn byte_range(lines: &[(usize, usize)], r: &Range<usize>, len: usize) -> Range<usize> {
    let start = lines.get(r.start).map_or(len, |l| l.0);
    let end = if r.end == 0 {
        start
    } else {
        lines.get(r.end - 1).map_or(len, |l| l.1)
    };
    start..end.max(start)
}

enum Out {
    Keep(usize),
    Changed {
        index: usize,
        source: Option<String>,
        metadata: Option<Map>,
    },
    New(Cell),
}

#[derive(Clone, Debug)]
enum Item {
    /// Notebook cells whose text is unchanged and read alike: kept whole.
    Original {
        cells: Vec<usize>,
        reads: Vec<ReadCell>,
    },
    /// A cell read from the text, and the notebook cell it stands for.
    Read {
        read: ReadCell,
        matched: Option<usize>,
    },
}

struct Plan {
    reading: Reading,
    items: Vec<Item>,
    header_same: bool,
}

/// A source's first line that is not blank, cut to 40 characters, for a
/// sentence.
fn first_line(src: &str) -> String {
    let line = py::splitlines(src)
        .into_iter()
        .map(py::strip)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let mut short: String = line.chars().take(40).collect();
    if short.len() < line.len() {
        short.push('\u{2026}');
    }
    short
}

/// The notebook's own text read back, and how its reading lines up with
/// the cells it was written from.
fn base_of(written: &Written, cells: &[Cell], metadata: &Map) -> Base {
    let reading = jupytext::read(&written.text, Some(metadata));
    let lines = line_spans(&written.text);
    let q = &reading.cells;
    let c = &written.chunks;
    let mut blocks = Vec::new();
    let mut block_of = vec![0; q.len()];
    let (mut ci, mut qi) = (0, 0);
    while ci < c.len() || qi < q.len() {
        let (mut cj, mut qj) = (ci + 1, qi + 1);
        loop {
            let cs = c.get(cj).map_or(usize::MAX, |x| x.1.start);
            let qs = q.get(qj).map_or(usize::MAX, |x| x.lines.start);
            if cs == qs {
                break;
            }
            if cs < qs {
                cj += 1;
            } else {
                qj += 1;
            }
        }
        let (cj, qj) = (cj.min(c.len()), qj.min(q.len()));
        for b in block_of.iter_mut().take(qj).skip(qi) {
            *b = blocks.len();
        }
        blocks.push((qi..qj, ci..cj));
        ci = cj;
        qi = qj;
    }
    let mut own: Vec<Option<Cell>> = vec![None; cells.len()];
    for (qs, cs) in &blocks {
        if qs.len() == 1 && cs.len() == 1 {
            let rc = &q[qs.start];
            let (i, range) = &c[cs.start];
            if rc.lines == *range && rc.cell.kind == cells[*i].kind {
                own[*i] = Some(rc.cell.clone());
            }
        }
    }
    if written.first_cell_in_header
        && let Some(fm) = &reading.front_matter
    {
        own[0] = Some(fm.cell.clone());
    }
    let header_end = written.header.end.max(reading.header.end).min(lines.len());
    Base {
        lines,
        reading,
        blocks,
        block_of,
        own,
        header_end,
    }
}

#[cfg(test)]
mod tests;
