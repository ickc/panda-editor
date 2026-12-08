//! Jupytext's Markdown format (`md:markdown`, format version 1.3): a
//! notebook written as its text, and a text read into cells, by Jupytext's
//! own rules (ported from Jupytext 1.19.7: `jupytext.py`, `header.py`,
//! `cell_to_text.py`, `cell_reader.py`, `stringparser.py`, `magics.py`,
//! `languages.py`; MIT, Copyright (c) 2018-2026 Marc Wouts:
//! `LICENSE-jupytext.txt`). Where this differs from Jupytext, the
//! difference is named here and in DESIGN.md ("Notebooks: the text and the
//! file").

use std::ops::Range;

use super::meta::{self, Filter};
use super::py::{self, Map, Val};
use super::yaml;

/// The Jupytext version whose rules are ported here, and against which
/// the tests' fixtures were made. Panda's texts do not name it: a header
/// written here has no `jupytext_version` (Panda is
/// not Jupytext, and a tool's version written here would be either a
/// claim to be it or a number to keep up). What says what a text is is
/// the format's own version, below.
pub const JUPYTEXT_VERSION: &str = "1.19.7";
/// The version of Jupytext's Markdown format that Panda writes, in the
/// header's `format_version`: Jupytext's own measure of what it can read
/// (it reads 1.0 to 1.3 of this format, and checks this and not its
/// tool's version).
pub const FORMAT_VERSION: &str = "1.3";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CellType {
    Code,
    Markdown,
    Raw,
}

impl CellType {
    pub fn name(self) -> &'static str {
        match self {
            CellType::Code => "code",
            CellType::Markdown => "markdown",
            CellType::Raw => "raw",
        }
    }

    pub fn from_name(s: &str) -> Option<CellType> {
        match s {
            "code" => Some(CellType::Code),
            "markdown" => Some(CellType::Markdown),
            "raw" => Some(CellType::Raw),
            _ => None,
        }
    }
}

/// A cell as Jupytext sees it: its kind, its source, its metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub kind: CellType,
    pub source: String,
    pub metadata: Map,
}

/// The format options a notebook's `jupytext` metadata may set that this
/// port follows.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub notebook_metadata_filter: Filter,
    pub cell_metadata_filter: Filter,
    pub split_at_heading: bool,
    pub cell_metadata_json: bool,
    pub hide_notebook_metadata: bool,
}

impl Options {
    /// `update_fmt_with_notebook_options`: the options in `metadata`'s
    /// `jupytext` section.
    pub fn of(metadata: &Map) -> Options {
        let j = py::get(metadata, "jupytext").and_then(Val::as_map);
        let get = |k: &str| j.and_then(|j| py::get(j, k));
        let flag = |k: &str| matches!(get(k), Some(Val::Bool(true)));
        Options {
            notebook_metadata_filter: Filter::from_val(get("notebook_metadata_filter")),
            cell_metadata_filter: Filter::from_val(get("cell_metadata_filter")),
            split_at_heading: flag("split_at_heading"),
            cell_metadata_json: flag("cell_metadata_json"),
            hide_notebook_metadata: flag("hide_notebook_metadata"),
        }
    }
}

/// `rearrange_jupytext_metadata`, the parts that move keys (older
/// Jupytext's names) into the `jupytext` section.
pub fn rearrange(metadata: &mut Map) {
    for (old, new) in [
        ("nbrmd_formats", "jupytext_formats"),
        ("nbrmd_format_version", "jupytext_format_version"),
    ] {
        if let Some(v) = py::remove(metadata, old) {
            py::set(metadata, new, v);
        }
    }
    let mut moves: Vec<(&str, Val)> = Vec::new();
    if let Some(v) = py::remove(metadata, "jupytext_formats") {
        moves.push(("formats", v));
    }
    if let Some(v) = py::remove(metadata, "jupytext_format_version") {
        moves.push((
            "text_representation",
            Val::Map(vec![("format_version".into(), v)]),
        ));
    }
    for k in ["main_language", "encoding", "executable"] {
        if let Some(v) = py::remove(metadata, k) {
            moves.push((k, v));
        }
    }
    let has_j = py::get(metadata, "jupytext").is_some();
    if moves.is_empty() && !has_j {
        return;
    }
    let j = py::map_entry(metadata, "jupytext");
    for (k, v) in moves {
        py::set(j, k, v);
    }
    if let Some(Val::Map(filters)) = py::remove(j, "metadata_filter") {
        if let Some(v) = py::get(&filters, "notebook") {
            py::set(j, "notebook_metadata_filter", v.clone());
        }
        if let Some(v) = py::get(&filters, "cells") {
            py::set(j, "cell_metadata_filter", v.clone());
        }
    }
    for level in ["notebook_metadata_filter", "cell_metadata_filter"] {
        if let Some(v) = py::get(j, level)
            && !matches!(v, Val::Str(_))
        {
            let s = Filter::from_val(Some(v)).to_string_form();
            py::set(j, level, Val::Str(s));
        }
    }
    if j.is_empty() && !has_j {
        py::remove(metadata, "jupytext");
    }
}

// ------------------------------------------------------------ writing

/// A notebook's text and where each part of it is: lines as Python's
/// `splitlines` counts them.
#[derive(Clone, Debug)]
pub struct Written {
    pub text: String,
    /// The header's lines (with the blank lines after it).
    pub header: Range<usize>,
    /// Whether the notebook's first cell (a raw cell holding a YAML block)
    /// is written inside the header, as Jupytext does.
    pub first_cell_in_header: bool,
    /// For each other cell, in order: its index in the notebook and its
    /// lines (without the blank lines after it).
    pub chunks: Vec<(usize, Range<usize>)>,
}

/// `cell_source`: a cell's source as lines.
fn cell_source(source: &str) -> Vec<String> {
    if source.is_empty() {
        return vec![String::new()];
    }
    let mut lines: Vec<String> = py::splitlines(source)
        .into_iter()
        .map(str::to_string)
        .collect();
    if source.ends_with('\n') {
        lines.push(String::new());
    }
    lines
}

/// `three_backticks_or_more`.
fn fence_for(lines: &[String]) -> String {
    let mut d = String::from("```");
    for line in lines {
        if !line.starts_with(d.as_str()) {
            continue;
        }
        let rest: String = line[d.len()..].to_string();
        for c in rest.chars() {
            if c != '`' {
                break;
            }
            d.push('`');
        }
        d.push('`');
    }
    d
}

/// `cell_language`: a `%%language` magic on the first line names the
/// cell's language (and leaves the source).
fn cell_language(
    source: &mut Vec<String>,
    default_language: &str,
) -> (Option<String>, Option<String>) {
    let Some(line) = source.first().cloned() else {
        return (None, None);
    };
    if default_language == "go" && go_double_percent(&line) {
        return (None, None);
    }
    if default_language == "csharp" {
        if let Some(rest) = line.strip_prefix("#!") {
            let lang = py::strip(rest).to_string();
            if meta::is_jupyter_language_exact(&lang) {
                source.remove(0);
                return (Some(lang), Some(String::new()));
            }
        }
    } else if let Some(magic) = line.strip_prefix("%%") {
        let (lang, args) = match magic.split_once(' ') {
            Some((l, a)) => (l.to_string(), a.to_string()),
            None => (magic.to_string(), String::new()),
        };
        // (Jupytext's custom magics are `""` when none are set, which makes
        // a bare `%%` a language too; Panda's difference: not, as no
        // reader gives the line back, and a save dropped it)
        if meta::is_jupyter_language_exact(&lang) {
            source.remove(0);
            return (Some(lang), Some(args));
        }
    }
    (None, None)
}

/// `^(%%\s*|%%\s+-.*)$`.
fn go_double_percent(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("%%") else {
        return false;
    };
    if py::is_blank(rest) {
        return true;
    }
    let t = py::lstrip(rest);
    t.len() < rest.len() && t.starts_with('-')
}

struct Exporter {
    kind: CellType,
    source: Vec<String>,
    metadata: Map,
    language: String,
    lines_to_next_cell: Option<i64>,
}

fn as_count(v: Option<&Val>) -> Option<i64> {
    match v? {
        Val::Int(s) => s.parse().ok(),
        Val::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

impl Exporter {
    fn new(cell: &Cell, default_language: &str, opts: &Options) -> Exporter {
        let mut source = cell_source(&cell.source);
        let mut metadata = meta::filter_metadata(
            &cell.metadata,
            &opts.cell_metadata_filter,
            &meta::ignore_cell_metadata(),
        );
        // Panda's difference: only a code cell (or
        // a raw cell written as code) has its `%%bash` line taken for its
        // language. Jupytext takes it in a Markdown or raw cell too, where
        // `<!-- #raw -->` cannot carry it and a region's `language=` is
        // given back only when it is not the notebook's language (a bare
        // `%%`, `%%python`), so the line was lost when the cell was read
        // back
        let not_code = match cell.kind {
            CellType::Code => false,
            CellType::Raw => !meta::is_active(".md", &metadata, false),
            CellType::Markdown => true,
        };
        let (language, magic_args) = if not_code {
            (None, None)
        } else {
            cell_language(&mut source, default_language)
        };
        if let Some(a) = magic_args.filter(|a| !a.is_empty()) {
            py::set(&mut metadata, "magic_args", Val::Str(a));
        }
        if let Some(l) = language.as_ref().filter(|l| !l.is_empty()) {
            py::set(&mut metadata, "language", Val::Str(l.clone()));
        }
        let language = language.filter(|l| !l.is_empty()).unwrap_or_else(|| {
            py::get(&cell.metadata, "language")
                .and_then(Val::as_str)
                .unwrap_or(default_language)
                .to_string()
        });
        if cell.kind == CellType::Raw
            && py::get(&metadata, "active").is_none()
            && !has_active_tag(&metadata)
        {
            py::set(&mut metadata, "active", Val::Str(String::new()));
        }
        Exporter {
            kind: cell.kind,
            source,
            metadata,
            language,
            lines_to_next_cell: as_count(py::get(&cell.metadata, "lines_to_next_cell")),
        }
    }

    fn is_code(&self) -> bool {
        self.kind == CellType::Code
            || (self.kind == CellType::Raw && py::get(&self.metadata, "active").is_some())
            || has_active_tag(&self.metadata)
    }

    fn html_comment(&self, metadata: &Map, code: &str, opts: &Options) -> Vec<String> {
        let start = if metadata.is_empty() {
            format!("<!-- #{code} -->")
        } else {
            format!(
                "<!-- #{code} {} -->",
                meta::metadata_to_text(None, metadata, opts.cell_metadata_json)
            )
        };
        let mut out = vec![start];
        out.extend(self.source.iter().cloned());
        out.push(format!("<!-- #end{code} -->"));
        out
    }

    fn cell_text(&mut self, opts: &Options) -> Vec<String> {
        if self.kind == CellType::Markdown {
            // a source that was a bare `%%` is empty now: Jupytext stops
            // there (an IndexError); Panda writes it as an empty cell
            if self.source.is_empty() {
                self.source.push(String::new());
            }
            let read_alone = |lines: &[String]| -> Option<Cell> {
                let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
                let mut r = CellReader::new(opts, "python");
                let (cell, pos, _) = r.read(&lines);
                (pos >= lines.len()).then_some(cell)
            };
            let region = |e: &Exporter| {
                let mut md = e.metadata.clone();
                let name = match py::remove(&mut md, "region_name") {
                    Some(Val::Str(s)) => s,
                    _ => "region".into(),
                };
                e.html_comment(&md, &name, opts)
            };
            let bare = read_alone(&self.source);
            if !self.metadata.is_empty()
                || bare.as_ref().is_none_or(|c| c.kind != CellType::Markdown)
            {
                return region(self);
            }
            // Panda's difference: also in a region,
            // when that reads back as the cell and bare does not, a cell
            // Jupytext's check passes but its reading changes: a first line
            // that is a marker (`<!-- #md -->`, read as one and dropped), or
            // blank (read as the blank lines between cells)
            let source = self.source.join("\n");
            let leading_blank =
                py::is_blank(&self.source[0]) && self.source.iter().any(|l| !py::is_blank(l));
            if leading_blank || bare.is_some_and(|c| c.source != source) {
                let r = region(self);
                if read_alone(&r).is_some_and(|c| c.source == source) {
                    return r;
                }
            }
            return self.source.clone();
        }
        // code_to_text. Panda's difference:
        // Jupytext comments a magic marked `# escape` (`%time x  # escape`
        // becomes `# %time x  # escape`), and its Markdown reader never
        // takes the comment off, so each round trip adds one (a save
        // wrote `# ` before the line every time). Panda writes the line as
        // it is, which both readers read as the cell's source.
        let source = self.source.clone();
        if matches!(py::get(&self.metadata, "active"), Some(Val::Str(s)) if s.is_empty()) {
            py::remove(&mut self.metadata, "active");
        }
        if let Some(Val::Str(l)) = py::remove(&mut self.metadata, "language") {
            self.language = l;
        }
        if self.kind == CellType::Raw && !meta::is_active(".md", &self.metadata, false) {
            let md = self.metadata.clone();
            return self.html_comment(&md, "raw", opts);
        }
        let options = meta::metadata_to_text(Some(&self.language), &self.metadata, false);
        let fence = fence_for(&self.source);
        let mut out = vec![format!("{fence}{options}")];
        out.extend(source);
        out.push(fence);
        out
    }
}

fn has_active_tag(metadata: &Map) -> bool {
    matches!(py::get(metadata, "tags"), Some(Val::List(t))
        if t.iter().any(|x| x.as_str().is_some_and(|s| s.starts_with("active-"))))
}

/// `^---\s*$`.
fn is_header_line(line: &str) -> bool {
    line.strip_prefix("---").is_some_and(py::is_blank)
}

/// Jupytext's text of a notebook (`jupytext --to md`, as the file it
/// writes: with a final line break).
///
/// Panda's one difference in the writing: a first raw cell that is a YAML
/// block goes into the header only when the header then reads back as
/// itself (the same front matter, ending at its own closing line). Lines
/// in it that Jupytext's header reader takes otherwise (a line beginning
/// `<!--`, which makes it read on to a `-->` past the header and so
/// swallow the cells after it; a `---`, which ends the header early; a
/// `jupyter:`, which joins the notebook's own section) make Jupytext's
/// text lose or change cells when read; Panda then writes that cell as
/// Jupytext writes any other raw cell (`<!-- #raw -->`), which reads back
/// as itself. Nor does it go into the header
/// when it has metadata the text shows (`tags`, `active`, …): the header
/// has no place for a cell's metadata, so Jupytext's text hid it, and an
/// edit that made such a cell the first (the cell before it removed or
/// moved) saved it without; it is written as a
/// raw cell with its metadata on its marker.
pub fn write(metadata: &Map, cells: &[Cell]) -> Written {
    let w = write_as(metadata, cells, true);
    if w.first_cell_in_header
        && (!header_reads_back(&w, &cells[0]) || shows_metadata(metadata, &cells[0]))
    {
        return write_as(metadata, cells, false);
    }
    w
}

/// Whether a cell has metadata its text shows (on a marker, a fence).
fn shows_metadata(metadata: &Map, c: &Cell) -> bool {
    let mut m = metadata.clone();
    rearrange(&mut m);
    let opts = Options::of(&m);
    !meta::filter_metadata(
        &c.metadata,
        &opts.cell_metadata_filter,
        &meta::ignore_cell_metadata(),
    )
    .is_empty()
}

/// Whether the header of `w`, which holds the first cell `c0`, is read
/// back by `read_header` as that cell and stops at its own closing line.
fn header_reads_back(w: &Written, c0: &Cell) -> bool {
    let lines = py::splitlines(&w.text);
    let h = read_header(&lines);
    let inner = py::splitlines(c0.source.trim_matches(['\n', '\t', ' ']));
    let mut want = vec!["---"];
    want.extend(&inner[1..inner.len() - 1]);
    want.push("---");
    // the header's last line: its closing `---` (or the `-->` of a hidden
    // one), before the blank lines after it
    let last = (w.header.start..w.header.end)
        .rev()
        .find(|&k| !lines.get(k).is_none_or(|l| l.is_empty()));
    h.front.is_some_and(|f| f.source == want.join("\n")) && Some(h.stop) == last
}

fn write_as(metadata: &Map, cells: &[Cell], fold: bool) -> Written {
    let mut metadata = metadata.clone();
    rearrange(&mut metadata);
    let default_language =
        meta::default_language(&mut metadata, true).unwrap_or_else(|| "python".into());
    let opts = Options::of(&metadata);

    // the header: a first raw cell that is a YAML block, then `jupyter:`
    let mut header: Vec<String> = Vec::new();
    let mut header_lines_to_next: Option<i64> = None;
    let mut first_in_header = false;
    if fold
        && let Some(c0) = cells.first()
        && c0.kind == CellType::Raw
    {
        let lines = py::splitlines(c0.source.trim_matches(['\n', '\t', ' ']));
        if lines.len() >= 2 && is_header_line(lines[0]) && is_header_line(lines[lines.len() - 1]) {
            header = lines[1..lines.len() - 1]
                .iter()
                .map(|s| s.to_string())
                .collect();
            header_lines_to_next = as_count(py::get(&c0.metadata, "lines_to_next_cell"));
            first_in_header = true;
        }
    }
    let body = if first_in_header { &cells[1..] } else { cells };
    let jupytext = py::map_entry(&mut metadata, "jupytext");
    py::set(
        jupytext,
        "text_representation",
        Val::Map(vec![
            ("extension".into(), Val::Str(".md".into())),
            ("format_name".into(), Val::Str("markdown".into())),
            ("format_version".into(), Val::Str(FORMAT_VERSION.into())),
        ]),
    );
    let shown = meta::filter_metadata(
        &metadata,
        &opts.notebook_metadata_filter,
        &meta::default_notebook_filter(),
    );
    if !shown.is_empty() {
        let dumped = yaml::safe_dump(&Val::Map(vec![("jupyter".into(), Val::Map(shown))]));
        header.extend(py::splitlines(&dumped).into_iter().map(str::to_string));
    }
    if !header.is_empty() {
        header.insert(0, "---".into());
        header.push("---".into());
        if opts.hide_notebook_metadata {
            header.splice(0..0, ["<!--".to_string(), String::new()]);
            header.extend([String::new(), "-->".to_string()]);
        }
    }

    // the cells, each with the blank lines after it
    let mut exporters: Vec<Exporter> = body
        .iter()
        .map(|c| Exporter::new(c, &default_language, &opts))
        .collect();
    let texts: Vec<Vec<String>> = exporters.iter_mut().map(|e| e.cell_text(&opts)).collect();
    let n = texts.len();
    let mut trailing = vec![0usize; n];
    for i in (0..n).rev() {
        let e = &exporters[i];
        let mut blanks = e.lines_to_next_cell.map_or(1, |x| x.max(0) as usize);
        if !e.is_code()
            && i + 1 < n
            && !exporters[i + 1].is_code()
            && !texts[i][0].starts_with("<!-- #")
            && !texts[i + 1][0].starts_with("<!-- #")
            && (!opts.split_at_heading || !texts[i + 1][0].starts_with('#'))
        {
            blanks += 1;
        }
        trailing[i] = blanks;
    }
    let header_blanks = match header_lines_to_next {
        Some(x) => x.max(0) as usize,
        None if n == 0 => 1,
        None if header.is_empty() => 0,
        None => 1,
    };

    let mut lines: Vec<String> = Vec::new();
    lines.extend(header);
    lines.extend(std::iter::repeat_n(String::new(), header_blanks));
    let header_range = 0..lines.len();
    let mut chunks = Vec::with_capacity(n);
    let offset = usize::from(first_in_header);
    for (i, t) in texts.into_iter().enumerate() {
        let start = lines.len();
        lines.extend(t);
        chunks.push((i + offset, start..lines.len()));
        lines.extend(std::iter::repeat_n(String::new(), trailing[i]));
    }
    let mut text = lines.join("\n");
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Written {
        text,
        header: header_range,
        first_cell_in_header: first_in_header,
        chunks,
    }
}

/// Jupytext's `StringParser`: whether a line starts inside a string.
pub struct StringParser {
    ignore: bool,
    python: bool,
    comment: Option<&'static str>,
    single: Option<u8>,
    triple: Option<u8>,
}

impl StringParser {
    pub fn new(language: Option<&str>) -> StringParser {
        StringParser {
            ignore: language.is_none(),
            python: language != Some("R"),
            comment: language.and_then(meta::comment_of),
            single: None,
            triple: None,
        }
    }

    pub fn is_quoted(&self) -> bool {
        !self.ignore && (self.single.is_some() || self.triple.is_some())
    }

    pub fn read_line(&mut self, line: &str) {
        if self.ignore {
            return;
        }
        if !self.is_quoted()
            && let Some(c) = self.comment
            && py::lstrip(line).starts_with(c)
        {
            return;
        }
        let mut triple_start: isize = -1;
        if let Some(t) = self.triple {
            let three = [t, t, t];
            if !line.as_bytes().windows(3).any(|w| w == three) {
                return;
            }
        } else if !line.contains(['"', '\'']) {
            return;
        }
        let b = line.as_bytes();
        for i in 0..b.len() {
            let c = b[i];
            if self.single.is_none()
                && self.triple.is_none()
                && let Some(com) = self.comment
                && com.as_bytes()[0] == c
                && b[i..].starts_with(com.as_bytes())
            {
                break;
            }
            if c != b'"' && c != b'\'' {
                continue;
            }
            if i >= 1 && b[i - 1] == b'\\' {
                continue;
            }
            if self.single == Some(c) {
                self.single = None;
                continue;
            }
            if self.single.is_some() {
                continue;
            }
            if !self.python {
                continue;
            }
            if i >= 2 && b[i - 2] == c && b[i - 1] == c && i as isize >= triple_start + 3 {
                if self.triple == Some(c) {
                    self.triple = None;
                    triple_start = i as isize;
                    continue;
                }
                if self.triple.is_some() {
                    continue;
                }
                self.triple = Some(c);
                triple_start = i as isize;
                continue;
            }
            if self.triple.is_some() {
                continue;
            }
            self.single = Some(c);
        }
        if self.python {
            self.single = None;
        }
    }
}

// ------------------------------------------------------------ reading

/// A cell read from a text, and where it is: its lines, from its first
/// (a fence, a region marker, or its first line of prose) to its last (a
/// closing marker, or its last line of prose).
#[derive(Clone, Debug)]
pub struct ReadCell {
    pub cell: Cell,
    pub lines: Range<usize>,
    /// The language its fence names, for colouring (a code cell's).
    pub fence_language: Option<String>,
}

/// A text read as Jupytext reads it.
#[derive(Clone, Debug)]
pub struct Reading {
    /// The notebook's metadata, as Jupytext's reader leaves it.
    pub metadata: Map,
    /// Why the header's YAML could not be read, if it could not (Jupytext
    /// stops there; Panda reads the cells with the options it had).
    pub header_error: Option<String>,
    /// The header's lines (with the blank line after it).
    pub header: Range<usize>,
    /// The header's lines outside `jupyter:`, as Jupytext's first raw
    /// cell, if any.
    pub front_matter: Option<ReadCell>,
    pub cells: Vec<ReadCell>,
}

/// `header_to_metadata_and_cell` for Markdown: the header's metadata, its
/// `jupyter` lines' presence, the front matter, and where the cells
/// begin. A YAML error is returned beside, not raised.
struct Header {
    metadata: Map,
    jupyter: bool,
    error: Option<String>,
    front: Option<Cell>,
    front_lines: Range<usize>,
    end: usize,
    /// The line the reading stopped at (the closing `---`, or the `-->`
    /// of a hidden header).
    stop: usize,
}

fn read_header(lines: &[&str]) -> Header {
    let mut header: Vec<&str> = Vec::new();
    let mut jupyter: Vec<&str> = Vec::new();
    let (mut in_jupyter, mut in_html_div, mut started, mut ended) = (false, false, false, false);
    let mut metadata: Map = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let mut first_line = None;
    while i < lines.len() {
        let line = lines[i];
        if i == 0 && line.starts_with("#!") {
            py::set(
                py::map_entry(&mut metadata, "jupytext"),
                "executable",
                Val::Str(line[2..].into()),
            );
            start = i + 1;
            i += 1;
            continue;
        }
        if i == 0 || (i == 1 && encoding(lines[0]).is_none()) {
            // Jupytext stops at an encoding other than UTF-8; Panda reads
            // such a line as text
            if encoding(line) == Some("utf-8") {
                py::set(
                    py::map_entry(&mut metadata, "jupytext"),
                    "encoding",
                    Val::Str(line.into()),
                );
                start = i + 1;
                i += 1;
                continue;
            }
        }
        if py::strip(line).starts_with("<!--") {
            in_html_div = true;
            i += 1;
            continue;
        }
        if in_html_div {
            if ended && line.contains("-->") {
                break;
            }
            if !started && py::strip(line).is_empty() {
                i += 1;
                continue;
            }
        }
        if is_header_line(line) {
            if !started {
                started = true;
                first_line = Some(i);
                i += 1;
                continue;
            }
            ended = true;
            if in_html_div {
                i += 1;
                continue;
            }
            break;
        }
        if !started && !py::strip(line).is_empty() {
            break;
        }
        if is_jupyter_line(line) {
            in_jupyter = true;
        } else if !line.is_empty() && !line.starts_with(py::is_space) {
            in_jupyter = false;
        }
        if in_jupyter {
            jupyter.push(line);
        } else {
            header.push(line);
        }
        i += 1;
    }
    if !ended {
        return Header {
            metadata,
            jupyter: false,
            error: None,
            front: None,
            front_lines: 0..0,
            end: start,
            stop: 0,
        };
    }
    // where the loop stopped (Python's `i` after its `for`)
    let i = i.min(lines.len().saturating_sub(1));
    let mut error = None;
    let has_jupyter = !jupyter.is_empty();
    if has_jupyter {
        match yaml::safe_load(&jupyter.join("\n")) {
            Ok(Val::Map(m)) => match py::get(&m, "jupyter") {
                Some(Val::Map(j)) => {
                    let extra = std::mem::take(&mut metadata);
                    metadata = j.clone();
                    recursive_update(&mut metadata, &extra);
                }
                Some(Val::Null) | None => {
                    error = Some("its `jupyter:` section is empty or not a mapping".into());
                }
                Some(_) => error = Some("its `jupyter:` section is not a mapping".into()),
            },
            Ok(_) => error = Some("its `jupyter:` section is not a mapping".into()),
            Err(e) => error = Some(e),
        }
    }
    let mut end = i;
    let lines_to_next_cell = if lines.len() > end + 1 {
        if !py::is_blank(lines[end + 1]) {
            0
        } else {
            end += 1;
            1
        }
    } else {
        0
    };
    let front = (!header.is_empty()).then(|| {
        let mut source = vec!["---"];
        source.extend(header.iter().copied());
        source.push("---");
        // (`pep8_lines_between_cells` is 1 for Markdown)
        let metadata = if lines_to_next_cell == 1 {
            Vec::new()
        } else {
            vec![(
                "lines_to_next_cell".to_string(),
                Val::Int(lines_to_next_cell.to_string()),
            )]
        };
        Cell {
            kind: CellType::Raw,
            source: source.join("\n"),
            metadata,
        }
    });
    Header {
        metadata,
        jupyter: has_jupyter,
        error,
        front,
        front_lines: first_line.unwrap_or(0)..end + 1,
        end: end + 1,
        stop: i,
    }
}

/// `^[ \t\f]*.*?coding[:=][ \t]*([-_.a-zA-Z0-9]+)`: the encoding a line
/// declares (Jupytext's pattern, whose comment is empty in Markdown).
fn encoding(line: &str) -> Option<&str> {
    let mut from = 0;
    while let Some(p) = line[from..].find("coding") {
        let at = from + p + "coding".len();
        if let Some(rest) = line[at..].strip_prefix([':', '=']) {
            let rest = rest.trim_start_matches([' ', '\t']);
            let n = rest
                .bytes()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
                .count();
            if n > 0 {
                return Some(&rest[..n]);
            }
        }
        from = at;
    }
    None
}

/// The metadata of a text's header, if it has one with a `jupyter:`
/// section (or why that section cannot be read). Only the text's first
/// megabyte is looked at.
pub fn header_metadata(text: &str) -> Option<Result<Map, String>> {
    let mut cut = text.len().min(1 << 20);
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let lines = py::splitlines(&text[..cut]);
    let h = read_header(&lines);
    if !h.jupyter {
        return None;
    }
    Some(match h.error {
        Some(e) => Err(e),
        None => Ok(h.metadata),
    })
}

/// `^jupyter\s*:\s*$`.
fn is_jupyter_line(line: &str) -> bool {
    line.strip_prefix("jupyter")
        .map(py::lstrip)
        .and_then(|r| r.strip_prefix(':'))
        .is_some_and(py::is_blank)
}

/// `recursive_update(target, update)`.
fn recursive_update(target: &mut Map, update: &Map) {
    for (k, v) in update {
        match v {
            Val::Null => {
                py::remove(target, k);
            }
            Val::Map(inner) => {
                let t = py::map_entry(target, k);
                recursive_update(t, inner);
            }
            other => py::set(target, k, other.clone()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EndCode {
    /// `^```\s*$`
    Default,
    /// `^` followed by this many backticks (a prefix: no end anchor)
    Prefix(usize),
}

impl EndCode {
    fn matches(self, line: &str) -> bool {
        match self {
            EndCode::Default => line.strip_prefix("```").is_some_and(py::is_blank),
            EndCode::Prefix(n) => line.len() >= n && line.bytes().take(n).all(|c| c == b'`'),
        }
    }
}

/// `start_code_re`'s groups for a line: (extra backticks, spaces,
/// language, rest), when the line opens a code cell.
fn start_code(line: &str) -> Option<(usize, String, String, String)> {
    let rest = line.strip_prefix("```")?;
    let extra = rest.bytes().take_while(|&c| c == b'`').count();
    let rest = &rest[extra..];
    let after_ws = py::lstrip(rest);
    let ws = &rest[..rest.len() - after_ws.len()];
    let word_end = after_ws.find(py::is_space).unwrap_or(after_ws.len());
    let mut lang = &after_ws[..word_end];
    if !meta::is_language_lower_or_upper(lang) {
        let mut found = None;
        for l in ["wolfram language", "WOLFRAM LANGUAGE"] {
            if let Some(r) = after_ws.strip_prefix(l)
                && (r.is_empty() || r.starts_with(py::is_space))
            {
                found = Some(l.len());
            }
        }
        lang = &after_ws[..found?];
    }
    let tail = &after_ws[lang.len()..];
    Some((extra, ws.to_string(), lang.to_string(), tail.to_string()))
}

/// `start_region_re`: `<!-- #region ... -->` and its kin: the region's
/// name and what is between it and `-->`.
fn start_region(line: &str) -> Option<(&'static str, String)> {
    let rest = py::lstrip(line.strip_prefix("<!--")?).strip_prefix('#')?;
    let name = ["region", "markdown", "md", "raw"]
        .into_iter()
        .find(|n| rest.starts_with(n))?;
    let rest = &rest[name.len()..];
    // `(.*)-->\s*$`: up to the last `-->` that only spaces follow
    let mut at = None;
    let mut from = 0;
    while let Some(p) = rest[from..].find("-->") {
        let p = from + p;
        if py::is_blank(&rest[p + 3..]) {
            at = Some(p);
        }
        from = p + 1;
    }
    Some((name, rest[..at?].to_string()))
}

fn end_region(line: &str, name: &str) -> bool {
    line.strip_prefix("<!--")
        .map(py::lstrip)
        .and_then(|r| r.strip_prefix('#'))
        .and_then(|r| r.strip_prefix("end"))
        .and_then(|r| r.strip_prefix(name))
        .map(py::lstrip)
        .and_then(|r| r.strip_prefix("-->"))
        .is_some_and(py::is_blank)
}

/// `MarkdownCellReader`: reads one cell.
struct CellReader<'a> {
    opts: &'a Options,
    default_language: String,
    metadata: Option<Map>,
    cell_type: Option<CellType>,
    language: Option<String>,
    in_region: bool,
    region: &'static str,
    end_code: EndCode,
    explicit_eoc: bool,
    lines_to_next_cell: i64,
    cell_metadata_json: bool,
    content_end: usize,
}

impl<'a> CellReader<'a> {
    fn new(opts: &'a Options, default_language: &str) -> CellReader<'a> {
        CellReader {
            opts,
            default_language: default_language.to_string(),
            metadata: None,
            cell_type: None,
            language: None,
            in_region: false,
            region: "region",
            end_code: EndCode::Default,
            explicit_eoc: false,
            lines_to_next_cell: 1,
            cell_metadata_json: opts.cell_metadata_json,
            content_end: 0,
        }
    }

    fn options_to_metadata(&mut self, groups: &(usize, String, String, String)) -> (String, Map) {
        let (extra, ws, lang, rest) = groups;
        self.end_code = EndCode::Prefix(3 + extra);
        let options = format!("{ws} {lang} {rest}");
        self.cell_metadata_json = self.cell_metadata_json || meta::is_json_metadata(&options);
        meta::text_to_metadata(&options, false)
    }

    fn option_line(&mut self, line: &str) {
        if let Some((name, rest)) = start_region(line) {
            self.in_region = true;
            self.region = name;
            self.cell_metadata_json = self.cell_metadata_json || meta::is_json_metadata(&rest);
            let (title, mut md) = meta::text_to_metadata(&rest, true);
            self.cell_type = Some(if name == "raw" {
                CellType::Raw
            } else {
                CellType::Markdown
            });
            if !title.is_empty() {
                py::set(&mut md, "title", Val::Str(title));
            }
            if name == "markdown" || name == "md" {
                py::set(&mut md, "region_name", Val::Str(name.into()));
            }
            self.metadata = Some(md);
        } else if let Some(g) = start_code(line) {
            let (lang, md) = self.options_to_metadata(&g);
            if matches!(py::get(&md, ".noeval"), Some(Val::Null)) {
                self.cell_type = Some(CellType::Markdown);
                self.metadata = Some(Vec::new());
                self.language = None;
            } else {
                self.language = Some(lang);
                self.metadata = Some(md);
            }
        }
    }

    /// `find_cell_end`: (end marker, next cell, explicit end).
    fn find_cell_end(&mut self, lines: &[&str]) -> (usize, usize, bool) {
        if self.in_region {
            for (i, line) in lines.iter().enumerate() {
                if end_region(line, self.region) {
                    return (i, i + 1, true);
                }
            }
        } else if self.metadata.is_none() {
            self.cell_type = Some(CellType::Markdown);
            let mut prev_blank = 0usize;
            let (mut in_explicit, mut in_indented) = (false, false);
            for (i, &line) in lines.iter().enumerate() {
                if in_explicit && self.end_code.matches(line) {
                    in_explicit = false;
                    continue;
                }
                if prev_blank > 0 && line.starts_with("    ") && !py::is_blank(line) {
                    in_indented = true;
                    prev_blank = 0;
                    continue;
                }
                if in_indented && !py::is_blank(line) && !line.starts_with("    ") {
                    in_indented = false;
                }
                if in_indented || in_explicit {
                    continue;
                }
                if start_region(line).is_some() {
                    if i > 1 && prev_blank > 0 {
                        return (i - 1, i, false);
                    }
                    return (i, i, false);
                }
                if let Some(g) = start_code(line) {
                    let (lang, md) = self.options_to_metadata(&g);
                    if !meta::is_language_lower_or_upper(&lang)
                        || matches!(py::get(&md, ".noeval"), Some(Val::Null))
                    {
                        in_explicit = true;
                        prev_blank = 0;
                        continue;
                    }
                    if i > 1 && prev_blank > 0 {
                        return (i - 1, i, false);
                    }
                    return (i, i, false);
                } else if line.starts_with("```{") {
                    in_explicit = true;
                    prev_blank = 0;
                    continue;
                }
                if line.starts_with("```") {
                    if prev_blank >= 2 {
                        return (i - 2, i, true);
                    }
                    in_explicit = true;
                    prev_blank = 0;
                    continue;
                }
                if self.opts.split_at_heading && line.starts_with('#') && prev_blank >= 1 {
                    return (i - 1, i, false);
                }
                if py::is_blank(line) {
                    prev_blank += 1;
                } else if prev_blank >= 2 {
                    return (i - 2, i, true);
                } else {
                    prev_blank = 0;
                }
            }
        } else {
            self.cell_type = Some(CellType::Code);
            let lang = self
                .language
                .clone()
                .filter(|l| !l.is_empty())
                .unwrap_or(self.default_language.clone());
            let mut parser = StringParser::new(Some(&lang));
            for (i, &line) in lines.iter().enumerate() {
                if i == 0 {
                    continue;
                }
                if parser.is_quoted() {
                    parser.read_line(line);
                    continue;
                }
                parser.read_line(line);
                if self.end_code.matches(line) {
                    return (i, i + 1, true);
                }
            }
            // Panda's one difference in the reading:
            // a string left open (`x = 1` then `'''`) hides every fence
            // after it, so the reading runs to the end of the text and
            // Jupytext takes the cell's own closing fence, its last line
            // but blank ones, for code. No cell's source can end with its
            // own closing fence (the writer picks one longer than any run
            // of backticks in it), so that line is the fence: without it,
            // a save wrote the fence into the cell, one more each time.
            if let Some(i) = (1..lines.len())
                .rev()
                .find(|&i| !py::is_blank(lines[i]))
                .filter(|&i| self.end_code.matches(lines[i]))
            {
                return (i, i + 1, true);
            }
        }
        (lines.len(), lines.len(), false)
    }

    /// `find_cell_content`: the content's lines (a range of `lines`) and
    /// where the next cell starts.
    fn find_cell_content(&mut self, lines: &[&str]) -> (Range<usize>, usize) {
        let (mut end_marker, mut next, explicit) = self.find_cell_end(lines);
        self.explicit_eoc = explicit;
        let start = if self.metadata.is_none() {
            self.metadata = Some(Vec::new());
            0
        } else {
            1
        };
        let mut content = start..end_marker.max(start);
        // the cell's own lines: with its closing marker when it has one
        let marker_closed = explicit && (self.in_region || self.cell_type == Some(CellType::Code));
        self.content_end = if marker_closed {
            end_marker + 1
        } else {
            end_marker
        };
        if self.cell_type == Some(CellType::Code) {
            let md = self.metadata.clone().unwrap_or_default();
            if !meta::is_active(".ipynb", &md, true) {
                if let Some(m) = self.metadata.as_mut()
                    && matches!(py::get(m, "active"), Some(Val::Str(s)) if s.is_empty())
                {
                    py::remove(m, "active");
                }
                self.cell_type = Some(CellType::Raw);
            } else if self.language.as_deref().is_none_or(str::is_empty) {
                self.cell_type = Some(CellType::Markdown);
                self.explicit_eoc = false;
                end_marker += 1;
                content = 0..end_marker.min(lines.len());
                self.content_end = end_marker.min(lines.len());
            }
        }
        let blank = |k: usize| py::is_blank(lines[k]);
        if next + 1 < lines.len() && blank(next) && !blank(next + 1) {
            next += 1;
        } else if self.explicit_eoc
            && next + 2 < lines.len()
            && blank(next)
            && blank(next + 1)
            && !blank(next + 2)
        {
            next += 2;
        }
        let total = lines.len();
        self.lines_to_next_cell = if end_marker < total {
            let mut l = next as i64 - end_marker as i64;
            if self.explicit_eoc {
                l -= 1;
            }
            if next >= total {
                l += 1;
            }
            l
        } else {
            1
        };
        (content, next)
    }

    /// `read`: one cell, where the next begins, and the cell's own lines.
    fn read(&mut self, lines: &[&str]) -> (Cell, usize, Range<usize>) {
        self.option_line(lines[0]);
        if let Some(m) = self.metadata.as_mut()
            && let Some(l) = py::remove(m, "language")
        {
            self.language = l.as_str().map(str::to_string);
        }
        let (content, mut next) = self.find_cell_content(lines);
        if next == 0 {
            // Jupytext would stop here ("Blocked at lines"); never loop
            next = 1;
        }
        let mut metadata = self.metadata.take().unwrap_or_default();
        if self.lines_to_next_cell != 1 {
            py::set(
                &mut metadata,
                "lines_to_next_cell",
                Val::Int(self.lines_to_next_cell.to_string()),
            );
        }
        if let Some(l) = self.language.as_ref().filter(|l| !l.is_empty()) {
            py::set(&mut metadata, "language", Val::Str(l.clone()));
        }
        let source = lines[content].join("\n");
        let own = 0..self.content_end.clamp(1, lines.len());
        (
            Cell {
                kind: self.cell_type.unwrap_or(CellType::Markdown),
                source,
                metadata,
            },
            next,
            own,
        )
    }
}

/// `set_main_and_cell_language`: a cell in another language than the
/// notebook's gets its `%%language` magic back.
///
/// `written_as`: the main language a notebook's text was written with,
/// when the text is a notebook's (Panda's difference:
/// for a notebook whose metadata names none, the writer takes Python and
/// Jupytext's reader guesses from the cells' magics, so a notebook of
/// `%%bash` cells read its own text back without them, and a save wrote
/// the cell without its `%%bash`).
fn set_main_and_cell_language(
    metadata: &mut Map,
    cells: &mut [&mut Cell],
    written_as: Option<&str>,
) {
    let main = match meta::default_language(metadata, false) {
        Some(m) => m,
        None if written_as.is_some() => written_as.unwrap_or_default().to_string(),
        None => {
            let mut counts: Vec<(String, f64)> = vec![("python".into(), 0.5)];
            for c in cells.iter() {
                if let Some(Val::Str(l)) = py::get(&c.metadata, "language") {
                    let u = meta::usual_language_name(l);
                    match counts.iter_mut().find(|(k, _)| *k == u) {
                        Some((_, n)) => *n += 1.0,
                        None => counts.push((u, 1.0)),
                    }
                }
            }
            let mut best = counts[0].clone();
            for c in &counts[1..] {
                if c.1 > best.1 {
                    best = c.clone();
                }
            }
            best.0
        }
    };
    let kernel_has_language = matches!(py::get(metadata, "kernelspec"), Some(Val::Map(k)) if py::get(k, "language").is_some());
    if !kernel_has_language && !cells.is_empty() {
        py::set(
            py::map_entry(metadata, "jupytext"),
            "main_language",
            Val::Str(main.clone()),
        );
    }
    for c in cells.iter_mut() {
        let Some(Val::Str(language)) = py::get(&c.metadata, "language").cloned() else {
            continue;
        };
        if language == main {
            py::remove(&mut c.metadata, "language");
            continue;
        }
        if meta::usual_language_name(&language) == main {
            continue;
        }
        if meta::is_jupyter_language_exact(&language) {
            py::remove(&mut c.metadata, "language");
            let magic = if main == "csharp" { "#!" } else { "%%" };
            let prefix = match py::remove(&mut c.metadata, "magic_args") {
                Some(Val::Str(a)) => format!("{magic}{language} {a}\n"),
                Some(other) => format!("{magic}{language} {}\n", py::dumps(&other)),
                None => format!("{magic}{language}\n"),
            };
            c.source = prefix + &c.source;
        }
    }
}

/// Jupytext's reading of a text (`jupytext.reads(text, "md")`): the
/// notebook's metadata and its cells, each with its lines. `fallback`:
/// the metadata of the notebook the text is of, to take the options from
/// when the header cannot be read (and the main language from when the
/// text names none: the one its text was written with); `None` for a text
/// alone.
pub fn read(text: &str, fallback: Option<&Map>) -> Reading {
    let lines = py::splitlines(text);
    let h = read_header(&lines);
    let mut metadata = h.metadata;
    let header_error = h.error;
    let options_from = if header_error.is_some() {
        fallback.cloned().unwrap_or_default()
    } else {
        metadata.clone()
    };
    let default_language =
        meta::default_language(&mut options_from.clone(), false).unwrap_or_else(|| "python".into());
    let opts = Options::of(&options_from);
    let front_matter = h.front.map(|cell| ReadCell {
        cell,
        lines: h.front_lines.clone(),
        fence_language: None,
    });
    let mut cells: Vec<ReadCell> = Vec::new();
    let mut pos = h.end.min(lines.len());
    let mut cell_metadata_json = false;
    while pos < lines.len() {
        let mut r = CellReader::new(&opts, &default_language);
        let (cell, next, own) = r.read(&lines[pos..]);
        cell_metadata_json |= r.cell_metadata_json;
        let fence_language = (cell.kind == CellType::Code)
            .then(|| r.language.clone())
            .flatten()
            .filter(|l| !l.is_empty());
        cells.push(ReadCell {
            cell,
            lines: pos + own.start..pos + own.end,
            fence_language,
        });
        pos += next;
    }
    {
        let mut all: Vec<&mut Cell> = Vec::new();
        let mut fm_cell = front_matter.clone();
        if let Some(f) = fm_cell.as_mut() {
            all.push(&mut f.cell);
        }
        all.extend(cells.iter_mut().map(|c| &mut c.cell));
        let written_as = fallback.map(|m| {
            meta::default_language(&mut m.clone(), true).unwrap_or_else(|| "python".into())
        });
        set_main_and_cell_language(&mut metadata, &mut all, written_as.as_deref());
    }
    let mut keys: Vec<String> = Vec::new();
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for c in front_matter.iter().chain(cells.iter()) {
        for (k, _) in &c.cell.metadata {
            if seen.insert(k) {
                keys.push(k.clone());
            }
        }
    }
    meta::update_metadata_filters(&mut metadata, h.jupyter, &keys);
    if cell_metadata_json {
        py::set_default(
            py::map_entry(&mut metadata, "jupytext"),
            "cell_metadata_json",
            Val::Bool(true),
        );
    }
    rearrange(&mut metadata);
    let tr = py::map_entry(
        py::map_entry(&mut metadata, "jupytext"),
        "text_representation",
    );
    py::set(tr, "extension", Val::Str(".md".into()));
    py::set(tr, "format_name", Val::Str("markdown".into()));
    Reading {
        metadata,
        header_error,
        header: 0..h.end.min(lines.len()),
        front_matter,
        cells,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(kind: CellType, source: &str) -> Cell {
        Cell {
            kind,
            source: source.into(),
            metadata: Vec::new(),
        }
    }

    #[test]
    fn writes_and_reads_a_small_notebook() {
        let md: Map = vec![(
            "kernelspec".into(),
            Val::Map(vec![
                ("display_name".into(), Val::Str("Python 3".into())),
                ("language".into(), Val::Str("python".into())),
                ("name".into(), Val::Str("python3".into())),
            ]),
        )];
        let mut code = cell(CellType::Code, "import math\nprint(math.pi)");
        code.metadata = vec![(
            "tags".into(),
            Val::List(vec![Val::Str("parameters".into())]),
        )];
        let cells = vec![
            cell(CellType::Markdown, "# Title\n\nSome *prose*."),
            cell(
                CellType::Markdown,
                "A second cell.\n\n```python\nnot_a_cell = 1\n```",
            ),
            code,
            cell(CellType::Code, "s = '''\n```\n'''"),
            cell(CellType::Raw, "<b>raw</b>"),
            cell(CellType::Markdown, "two blanks\n\n\ninside"),
            cell(CellType::Code, ""),
        ];
        let w = write(&md, &cells);
        let expected = "---\njupyter:\n  jupytext:\n    text_representation:\n      extension: .md\n      format_name: markdown\n      format_version: '1.3'\n  kernelspec:\n    display_name: Python 3\n    language: python\n    name: python3\n---\n\n# Title\n\nSome *prose*.\n\n<!-- #region -->\nA second cell.\n\n```python\nnot_a_cell = 1\n```\n<!-- #endregion -->\n\n```python tags=[\"parameters\"]\nimport math\nprint(math.pi)\n```\n\n````python\ns = '''\n```\n'''\n````\n\n<!-- #raw -->\n<b>raw</b>\n<!-- #endraw -->\n\n<!-- #region -->\ntwo blanks\n\n\ninside\n<!-- #endregion -->\n\n```python\n\n```\n";
        assert_eq!(w.text, expected);
        let r = read(&w.text, None);
        assert!(r.header_error.is_none());
        assert_eq!(r.cells.len(), cells.len());
        for (rc, c) in r.cells.iter().zip(&cells) {
            assert_eq!(rc.cell.kind, c.kind);
            assert_eq!(rc.cell.source, c.source);
        }
        for ((i, range), rc) in w.chunks.iter().zip(&r.cells) {
            assert_eq!(range, &rc.lines, "cell {i}");
        }
    }
}
