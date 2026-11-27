//! A text notebook alone (a Markdown file with Jupytext's header): the
//! file is the text. How to tell one from a note, its cells, and the
//! conversions of "Save a copy".

use super::json::{self, Style};
use super::jupytext::{self, Cell, CellType};
use super::py::{self, Map, Val};
use super::{Layout, Notebook, NotebookError, TextCell, line_spans};

/// Whether a Markdown text is a notebook: its YAML header has a
/// `jupyter:` mapping holding `jupytext` or `kernelspec`, and does not say
/// it is in another of Jupytext's formats (MyST, pandoc's, Quarto's).
pub fn is_text_notebook(text: &str) -> bool {
    let Some(Ok(m)) = jupytext::header_metadata(text) else {
        return false;
    };
    if let Some(f) = py::path_str(&m, &["jupytext", "text_representation", "format_name"])
        && f != "markdown"
    {
        return false;
    }
    py::get(&m, "jupytext").is_some() || py::get(&m, "kernelspec").is_some()
}

/// A text notebook read: its metadata, its header's error if it could not
/// be read, its layout (each cell's kind, bytes and language), and its
/// cells (the front matter, if any, first: the layout's `notebook_cell`
/// indexes this list).
#[derive(Clone, Debug)]
pub struct TextNotebook {
    pub metadata: Map,
    pub header_error: Option<String>,
    pub layout: Layout,
    pub cells: Vec<Cell>,
}

/// Read a text notebook as Jupytext reads it.
pub fn read_text_notebook(text: &str) -> TextNotebook {
    let r = jupytext::read(text, None);
    let lines = line_spans(text);
    let span = |r: &std::ops::Range<usize>| super::byte_range(&lines, r, text.len());
    let mut cells = Vec::new();
    let offset = usize::from(r.front_matter.is_some());
    if let Some(f) = &r.front_matter {
        cells.push(f.cell.clone());
    }
    let mut layout_cells = Vec::new();
    for (k, rc) in r.cells.iter().enumerate() {
        layout_cells.push(TextCell {
            kind: rc.cell.kind,
            range: span(&rc.lines),
            language: rc.fence_language.clone(),
            notebook_cell: Some(k + offset),
        });
        cells.push(rc.cell.clone());
    }
    TextNotebook {
        metadata: r.metadata,
        header_error: r.header_error,
        layout: Layout {
            header: span(&r.header),
            cells: layout_cells,
        },
        cells,
    }
}

/// "Save a copy as a notebook": the `.ipynb` file `jupytext --to ipynb`
/// writes for a text (nbformat 4.5, nbformat's formatting, new cell
/// identifiers), with no outputs.
pub fn text_to_ipynb(text: &str) -> Result<Vec<u8>, NotebookError> {
    let tn = read_text_notebook(text);
    if let Some(e) = tn.header_error {
        return Err(NotebookError::Request(format!(
            "The header cannot be read: {e}"
        )));
    }
    let mut metadata = tn.metadata;
    if let Some(Val::Map(j)) = py::get_mut(&mut metadata, "jupytext") {
        py::remove(j, "text_representation");
        if j.is_empty() {
            py::remove(&mut metadata, "jupytext");
        }
    }
    let mut ids: Vec<String> = Vec::new();
    let cells: Vec<Val> = tn
        .cells
        .iter()
        .map(|c| {
            let mut m: Map = vec![("cell_type".into(), Val::Str(c.kind.name().into()))];
            if c.kind == CellType::Code {
                m.push(("execution_count".into(), Val::Null));
            }
            m.push(("id".into(), Val::Str(super::new_id(&mut ids))));
            m.push(("metadata".into(), Val::Map(c.metadata.clone())));
            if c.kind == CellType::Code {
                m.push(("outputs".into(), Val::List(Vec::new())));
            }
            m.push((
                "source".into(),
                Val::List(
                    py::splitlines_keepends(&c.source)
                        .into_iter()
                        .map(|l| Val::Str(l.into()))
                        .collect(),
                ),
            ));
            Val::Map(m)
        })
        .collect();
    let nb = Val::Map(vec![
        ("cells".into(), Val::List(cells)),
        ("metadata".into(), sorted(Val::Map(metadata))),
        ("nbformat".into(), Val::Int("4".into())),
        ("nbformat_minor".into(), Val::Int("5".into())),
    ]);
    let mut s = String::new();
    json::write_val(&mut s, &sorted(nb), "", &Style::nbformat());
    s.push('\n');
    Ok(s.into_bytes())
}

/// Keys sorted at every level, as `json.dumps(sort_keys=True)` writes.
fn sorted(v: Val) -> Val {
    match v {
        Val::Map(mut m) => {
            m.sort_by(|a, b| a.0.cmp(&b.0));
            Val::Map(m.into_iter().map(|(k, v)| (k, sorted(v))).collect())
        }
        Val::List(l) => Val::List(l.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// "Save a copy as Markdown": an `.ipynb`'s text.
pub fn ipynb_to_text(bytes: Vec<u8>) -> Result<String, NotebookError> {
    Ok(Notebook::read(bytes)?.text().to_string())
}
