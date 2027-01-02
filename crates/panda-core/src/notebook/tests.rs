//! Property tests of the notebook module: random notebooks with hostile
//! cell sources, written in every formatting style a file may have; the
//! text put back gives the bytes; an edit changes only what it edits.
//! (Against Jupytext itself: `tests/notebook.rs`.)

use proptest::prelude::*;

use super::json::{self, Style};
use super::jupytext::{self, Cell, CellType};
use super::py::{self, Map, Val};
use super::*;

/// A small deterministic generator (the seed comes from proptest).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, p: f64) -> bool {
        (self.next() % 10_000) as f64 / 10_000.0 < p
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

/// Lines a cell's source is made of: fences of every length, region and
/// raw markers, header lines, quotes that open strings, magics, blank
/// runs, Unicode, long lines.
const HOSTILE: &[&str] = &[
    "",
    "",
    "",
    "   ",
    "x = 1",
    "print('hi')",
    "# Heading",
    "## Sub",
    "    indented",
    "```",
    "````",
    "`````",
    "```python",
    "````python",
    "```python tags=[\"x\"]",
    "```R",
    "```text",
    "~~~",
    "<!-- #region -->",
    "<!-- #endregion -->",
    "<!-- #raw -->",
    "<!-- #endraw -->",
    "<!-- #md -->",
    "<!-- #region tags=[\"a\"] -->",
    "---",
    "...",
    "jupyter:",
    "  kernelspec:",
    "'''",
    "\"\"\"",
    "s = '''",
    "%%bash",
    "%%",
    "%time x  # escape",
    "%matplotlib inline",
    "é ü 中文 😀",
    "\u{2028}",
    "tab\there",
    "- item",
    "> quote",
    "\\",
    "{\"a\": 1}",
];

/// Lines for a new source that Jupytext reads back as itself.
const CLEAN: &[&str] = &[
    "alpha",
    "beta = 2",
    "print(beta)",
    "gamma delta",
    "z = [1, 2]",
    "word word word",
];

fn hostile_source(r: &mut Rng) -> String {
    let n = *r.pick(&[0, 1, 1, 2, 3, 5, 8]);
    let mut lines: Vec<String> = (0..n).map(|_| r.pick(HOSTILE).to_string()).collect();
    if r.chance(0.05) {
        lines.push("y".repeat(3000));
    }
    let sep = *r.pick(&["\n", "\n", "\n", "\n", "\n", "\r\n", "\r"]);
    let mut s = lines.join(sep);
    if r.chance(0.3) {
        s.push_str(&"\n".repeat(*r.pick(&[1, 1, 2, 3])));
    }
    s
}

fn clean_source(r: &mut Rng) -> String {
    let n = 1 + r.below(3);
    (0..n)
        .map(|_| r.pick(CLEAN).to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

fn s(x: &str) -> Val {
    Val::Str(x.into())
}

fn random_cell(r: &mut Rng, clean: bool) -> Cell {
    let kind = *r.pick(&[
        CellType::Code,
        CellType::Code,
        CellType::Markdown,
        CellType::Markdown,
        CellType::Raw,
    ]);
    let mut metadata: Map = Vec::new();
    if r.chance(0.2) {
        metadata.push((
            "tags".into(),
            Val::List(vec![s(r.pick(&["a", "b", "parameters"]))]),
        ));
    }
    if r.chance(0.1) {
        metadata.push(("collapsed".into(), Val::Bool(true)));
    }
    if r.chance(0.05) {
        metadata.push((
            "ExecuteTime".into(),
            Val::Map(vec![("end".into(), s("2026-11-27"))]),
        ));
    }
    Cell {
        kind,
        source: if clean {
            clean_source(r)
        } else {
            hostile_source(r)
        },
        metadata,
    }
}

/// How a file is written: its indentation (none: on one line), line
/// break, final line break, keys' order, `\u` escapes, sources as one
/// string or lines, keys nbformat does not know.
#[derive(Clone, Debug)]
struct FileStyle {
    unit: Option<&'static str>,
    nl: &'static str,
    final_nl: bool,
    shuffle: bool,
    ascii: bool,
    source_string: bool,
    unknown_keys: bool,
    ids: bool,
}

fn random_style(r: &mut Rng) -> FileStyle {
    FileStyle {
        unit: *r.pick(&[
            Some(" "),
            Some(" "),
            Some("  "),
            Some("    "),
            Some("\t"),
            None,
        ]),
        nl: r.pick(&["\n", "\n", "\r\n"]),
        final_nl: r.chance(0.7),
        shuffle: r.chance(0.3),
        ascii: r.chance(0.3),
        source_string: r.chance(0.3),
        unknown_keys: r.chance(0.3),
        ids: r.chance(0.7),
    }
}

fn shuffled(r: &mut Rng, mut m: Map, shuffle: bool) -> Map {
    if shuffle {
        for i in (1..m.len()).rev() {
            let j = r.below(i + 1);
            m.swap(i, j);
        }
    } else {
        m.sort_by(|a, b| a.0.cmp(&b.0));
    }
    m
}

fn lines_val(src: &str) -> Val {
    Val::List(py::splitlines_keepends(src).into_iter().map(s).collect())
}

/// A notebook file, written in `st`.
fn file_of(r: &mut Rng, cells: &[Cell], kernel: Option<&str>, st: &FileStyle) -> Vec<u8> {
    let mut cell_vals = Vec::new();
    for (k, c) in cells.iter().enumerate() {
        let mut m: Map = vec![
            ("cell_type".into(), s(c.kind.name())),
            ("metadata".into(), Val::Map(c.metadata.clone())),
            (
                "source".into(),
                if st.source_string {
                    s(&c.source)
                } else {
                    lines_val(&c.source)
                },
            ),
        ];
        if st.ids {
            m.push(("id".into(), s(&format!("cell-{k:04}"))));
        }
        if c.kind == CellType::Code {
            m.push(("execution_count".into(), Val::Int(k.to_string())));
            m.push((
                "outputs".into(),
                Val::List(vec![Val::Map(vec![
                    ("output_type".into(), s("stream")),
                    ("name".into(), s("stdout")),
                    ("text".into(), lines_val("out é\n")),
                ])]),
            ));
        }
        if st.unknown_keys {
            m.push((
                "x-unknown".into(),
                Val::Map(vec![("k".into(), Val::List(vec![Val::Null]))]),
            ));
        }
        cell_vals.push(Val::Map(shuffled(r, m, st.shuffle)));
    }
    let mut meta: Map = Vec::new();
    if let Some(lang) = kernel {
        meta.push((
            "kernelspec".into(),
            Val::Map(vec![
                ("display_name".into(), s("Kernel ✓")),
                ("language".into(), s(lang)),
                ("name".into(), s("k")),
            ]),
        ));
    }
    meta.push((
        "language_info".into(),
        Val::Map(vec![("name".into(), s("python"))]),
    ));
    let mut root: Map = vec![
        ("cells".into(), Val::List(cell_vals)),
        ("metadata".into(), Val::Map(meta)),
        ("nbformat".into(), Val::Int("4".into())),
        (
            "nbformat_minor".into(),
            Val::Int(if st.ids { "5" } else { "4" }.into()),
        ),
    ];
    if st.unknown_keys {
        root.push(("x-top".into(), s("kept")));
    }
    let root = shuffled(r, root, st.shuffle);
    let style = Style {
        nl: st.nl,
        unit: st.unit.map(str::to_string),
        colon: if st.unit.is_some() {
            ": ".into()
        } else {
            ":".into()
        },
        comma: ",".into(),
        ascii: st.ascii,
    };
    let mut out = String::new();
    json::write_val(&mut out, &Val::Map(root), "", &style);
    if st.final_nl {
        out.push_str(st.nl);
    }
    out.into_bytes()
}

struct Case {
    cells: Vec<Cell>,
    style: FileStyle,
    bytes: Vec<u8>,
}

fn random_case(seed: u64, clean: bool) -> Case {
    let mut r = Rng(seed | 1);
    let n = r.below(9);
    let cells: Vec<Cell> = (0..n)
        .map(|_| {
            let hostile = r.chance(0.2);
            random_cell(&mut r, clean && !hostile)
        })
        .collect();
    let kernel = *r.pick(&[Some("python"), Some("python"), Some("R"), None]);
    let style = random_style(&mut r);
    let bytes = file_of(&mut r, &cells, kernel, &style);
    Case {
        cells,
        style,
        bytes,
    }
}

/// The text the person would have after editing the notebook's cells to
/// `cells` (Jupytext's text of that notebook).
fn text_for(nb: &Notebook, cells: &[Cell]) -> String {
    jupytext::write(&nb.metadata, cells).text
}

/// How many distinct sources (up to formatting) two lists hold together,
/// if neither has a duplicate of its own.
fn distinct_count(a: &[Cell], b: &[Cell]) -> usize {
    let mut all: Vec<String> = a
        .iter()
        .chain(b)
        .map(|c| black_invariant(&c.source))
        .collect();
    for list in [a, b] {
        let mut v: Vec<String> = list.iter().map(|c| black_invariant(&c.source)).collect();
        let n = v.len();
        v.sort();
        v.dedup();
        if v.len() != n {
            return usize::MAX;
        }
    }
    all.sort();
    all.dedup();
    all.len()
}

/// Whether Jupytext reads a notebook's text back as its cells.
fn faithful(nb_meta: &Map, cells: &[Cell]) -> bool {
    let text = jupytext::write(nb_meta, cells).text;
    let r = jupytext::read(&text, Some(nb_meta));
    let read: Vec<(CellType, &str)> = r
        .front_matter
        .iter()
        .chain(r.cells.iter())
        .map(|c| (c.cell.kind, c.cell.source.as_str()))
        .collect();
    let want: Vec<(CellType, &str)> = cells.iter().map(|c| (c.kind, c.source.as_str())).collect();
    read == want
}

fn cell_bytes(nb: &Notebook) -> Vec<&[u8]> {
    nb.cell_nodes()
        .iter()
        .map(|n| &nb.bytes[n.start..n.end])
        .collect()
}

fn logical(nb: &Notebook) -> Vec<Cell> {
    nb.cells.iter().map(|c| c.cell.clone()).collect()
}

/// Where two byte strings first differ, with some context (for a
/// failure's message: whole files would drown it).
fn first_diff(a: &[u8], b: &[u8]) -> String {
    let at = a
        .iter()
        .zip(b)
        .position(|(x, y)| x != y)
        .unwrap_or(a.len().min(b.len()));
    let from = at.saturating_sub(80);
    format!(
        "differ at byte {at} (lengths {} and {}):\n  {:?}\n  {:?}",
        a.len(),
        b.len(),
        String::from_utf8_lossy(&a[from..(at + 80).min(a.len())]),
        String::from_utf8_lossy(&b[from..(at + 80).min(b.len())]),
    )
}

/// The cases of each property test: `PROPTEST_CASES` from the
/// environment when set (a long hunt), else `default` (an explicit count
/// in the config would override the environment).
fn cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

macro_rules! same_bytes {
    ($a:expr, $b:expr) => {{
        let (a, b): (&[u8], &[u8]) = ($a, $b);
        prop_assert!(a == b, "{}", first_diff(a, b));
    }};
    ($a:expr, $b:expr, $($ctx:tt)+) => {{
        let (a, b): (&[u8], &[u8]) = ($a, $b);
        prop_assert!(a == b, "{} {}", first_diff(a, b), format!($($ctx)+));
    }};
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(400), max_global_rejects: cases(400).saturating_mul(250).max(100_000), ..ProptestConfig::default() })]

    /// (a) The text put back gives the bytes, whatever the cells and the
    /// file's style; reading never fails on a notebook.
    #[test]
    fn the_text_put_back_gives_the_bytes(seed in any::<u64>()) {
        let c = random_case(seed, false);
        let nb = Notebook::read(c.bytes.clone()).unwrap();
        let saved = nb.with_text(nb.text()).unwrap();
        prop_assert!(!saved.changed);
        same_bytes!(saved.notebook.bytes(), &c.bytes[..]);
        // and by a full reading (not the shortcut for the same text)
        let saved = nb.put_back(nb.text()).unwrap();
        same_bytes!(saved.notebook.bytes(), &c.bytes[..], "{:?}", c.style);
    }

    /// (b) One cell's source edited: only that cell's `source` value
    /// changes, written in the file's style.
    #[test]
    fn one_cell_edited_changes_only_its_source(seed in any::<u64>()) {
        let c = random_case(seed, true);
        prop_assume!(!c.cells.is_empty());
        let nb = Notebook::read(c.bytes.clone()).unwrap();
        let mut r = Rng(seed.rotate_left(17) | 1);
        let i = r.below(c.cells.len());
        let mut cells = logical(&nb);
        cells[i].source = clean_source(&mut r);
        prop_assume!(cells[i].source != c.cells[i].source);
        // a duplicate's twin may take its place (Jupytext's matching)
        let mut sources: Vec<String> = cells.iter().map(|c| black_invariant(&c.source)).collect();
        sources.sort();
        prop_assume!(sources.windows(2).all(|w| w[0] != w[1]));
        prop_assume!(faithful(&nb.metadata, &logical(&nb)) && faithful(&nb.metadata, &cells));
        // (an edited front matter is a header change: not this property)
        prop_assume!(!(i == 0 && nb.written.first_cell_in_header));
        let saved = nb.with_text(&text_for(&nb, &cells)).unwrap();
        let new = &saved.notebook;
        prop_assert_eq!(new.len(), nb.len());
        // each cell followed to itself (power mode's running cell)
        prop_assert_eq!(&saved.from, &(0..nb.len()).map(Some).collect::<Vec<_>>());
        let (old_b, new_b) = (cell_bytes(&nb), cell_bytes(new));
        for j in 0..nb.len() {
            if j != i {
                same_bytes!(old_b[j], new_b[j], "cell {}", j);
            }
        }
        prop_assert_eq!(new.cell(i).unwrap().1, cells[i].source.as_str());
        // outside cell i's source value, the file is the same
        let (on, nn) = (&nb.cell_nodes()[i], &new.cell_nodes()[i]);
        let (os, ns) = (on.get("source").unwrap(), nn.get("source").unwrap());
        same_bytes!(&c.bytes[..os.start], &new.bytes[..ns.start]);
        same_bytes!(&c.bytes[os.end..], &new.bytes[ns.end..]);
        prop_assert_eq!(os.items().is_some(), ns.items().is_some());
    }

    /// (c) A cell inserted, removed or moved: every other cell's bytes are
    /// the same, and (d) the file is JSON whose cells are the text's.
    #[test]
    fn cells_inserted_removed_moved(seed in any::<u64>(), what in 0..3u8) {
        moved_holds(seed, what)?;
    }

    /// In a notebook Jupytext cannot read back (hostile cells), an edit
    /// to a cell far from them leaves them as they were.
    #[test]
    fn hostile_cells_far_from_an_edit_are_kept(seed in any::<u64>()) {
        hostile_far_holds(seed)?;
    }

    /// Any text at all is put back without error, as JSON that reads back.
    #[test]
    fn any_text_is_put_back(seed in any::<u64>()) {
        let c = random_case(seed, false);
        let nb = Notebook::read(c.bytes.clone()).unwrap();
        let mut r = Rng(seed.rotate_left(3) | 1);
        let mut lines: Vec<String> = py::splitlines(nb.text()).iter().map(|s| s.to_string()).collect();
        for _ in 0..1 + r.below(4) {
            let at = r.below(lines.len() + 1);
            match r.below(3) {
                0 => lines.insert(at, r.pick(HOSTILE).to_string()),
                1 if at < lines.len() => {
                    lines.remove(at);
                }
                _ => lines.insert(at, String::new()),
            }
        }
        let text = lines.join("\n");
        let saved = match nb.with_text(&text) {
            Ok(saved) => saved,
            // refused only where the reading merges cells
            Err(NotebookError::Misread { .. }) => {
                prop_assert!((0..nb.base.blocks.len()).any(|b| !nb.read_alike(b)));
                return Ok(());
            }
            // or where a cell written would not read back as itself:
            // hostile lines typed in a cell may be read so that no text of
            // the cell reads as it (a `%%bash` that guesses the main
            // language)
            Err(NotebookError::ReadsBack { .. }) => return Ok(()),
            // or where a hostile line typed leaves a fence open that runs on
            // into a cell the edit did not touch
            Err(NotebookError::Joined { .. } | NotebookError::Rewritten { .. }) => return Ok(()),
            Err(e) => return Err(TestCaseError::fail(e.to_string())),
        };
        let again = Notebook::read(saved.notebook.bytes().to_vec()).unwrap();
        prop_assert_eq!(again.len(), saved.notebook.len());
    }

    /// The scanner takes any bytes: a value or an error, never a panic.
    #[test]
    fn any_bytes_are_read_or_refused(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        let _ = Notebook::read(bytes);
    }

    /// A notebook's bytes cut or changed anywhere: read or refused.
    #[test]
    fn damaged_notebooks_are_read_or_refused(seed in any::<u64>(), at in any::<usize>(), byte in any::<u8>()) {
        let c = random_case(seed, false);
        let mut b = c.bytes.clone();
        if !b.is_empty() {
            let at = at % b.len();
            if byte % 2 == 0 {
                b.truncate(at);
            } else {
                b[at] = byte;
            }
        }
        if let Ok(nb) = Notebook::read(b.clone()) {
            let saved = nb.with_text(nb.text()).unwrap();
            same_bytes!(saved.notebook.bytes(), &b[..]);
        }
    }
}

#[test]
fn every_style_keeps_its_bytes_on_an_edit() {
    // one notebook in each style, one cell edited: the edited value is
    // written in that style
    for unit in [Some(" "), Some("  "), Some("    "), Some("\t"), None] {
        for nl in ["\n", "\r\n"] {
            for ascii in [false, true] {
                for source_string in [false, true] {
                    let st = FileStyle {
                        unit,
                        nl,
                        final_nl: true,
                        shuffle: false,
                        ascii,
                        source_string,
                        unknown_keys: true,
                        ids: true,
                    };
                    let cells = vec![
                        Cell {
                            kind: CellType::Markdown,
                            source: "# Té".into(),
                            metadata: vec![],
                        },
                        Cell {
                            kind: CellType::Code,
                            source: "x = 1\ny = 2".into(),
                            metadata: vec![],
                        },
                    ];
                    let mut r = Rng(5);
                    let bytes = file_of(&mut r, &cells, Some("python"), &st);
                    let nb = Notebook::read(bytes.clone()).unwrap();
                    let text = nb.text().replace("y = 2", "y = 3\nz = 'é'");
                    let new = nb.with_text(&text).unwrap().notebook;
                    let src = new.cell_nodes()[1].get("source").unwrap();
                    let written = std::str::from_utf8(&new.bytes[src.start..src.end]).unwrap();
                    let expected = match (source_string, unit, ascii) {
                        (true, _, false) => "\"x = 1\\ny = 3\\nz = 'é'\"".to_string(),
                        (true, _, true) => "\"x = 1\\ny = 3\\nz = '\\u00e9'\"".to_string(),
                        (false, Some(u), a) => {
                            let ind = format!("{nl}{}", u.repeat(4));
                            let e = if a { "\\u00e9" } else { "é" };
                            format!(
                                "[{ind}\"x = 1\\n\",{ind}\"y = 3\\n\",{ind}\"z = '{e}'\"{nl}{}]",
                                u.repeat(3)
                            )
                        }
                        (false, None, a) => {
                            let e = if a { "\\u00e9" } else { "é" };
                            format!("[\"x = 1\\n\",\"y = 3\\n\",\"z = '{e}'\"]")
                        }
                    };
                    assert_eq!(written, expected, "{st:?}");
                    // and nothing else moved
                    let old_src = nb.cell_nodes()[1].get("source").unwrap();
                    assert_eq!(&bytes[..old_src.start], &new.bytes[..src.start]);
                    assert_eq!(&bytes[old_src.end..], &new.bytes[src.end..]);
                }
            }
        }
    }
}

#[test]
fn a_new_cell_is_written_like_its_neighbours() {
    let src = "{\n \"cells\": [\n  {\n   \"cell_type\": \"code\",\n   \"execution_count\": 1,\n   \"id\": \"aaaa\",\n   \"metadata\": {},\n   \"outputs\": [],\n   \"source\": [\n    \"x = 1\"\n   ]\n  }\n ],\n \"metadata\": {\n  \"kernelspec\": {\n   \"display_name\": \"Python 3\",\n   \"language\": \"python\",\n   \"name\": \"python3\"\n  }\n },\n \"nbformat\": 4,\n \"nbformat_minor\": 5\n}\n";
    let nb = Notebook::read(src.as_bytes().to_vec()).unwrap();
    let text = format!("{}\n```python tags=[\"t\"]\ny = 2\n```\n", nb.text());
    let saved = nb.with_text(&text).unwrap();
    let out = String::from_utf8(saved.notebook.bytes().to_vec()).unwrap();
    let id = saved.notebook.cell_id(1).unwrap().to_string();
    assert_eq!(id.len(), 8);
    let want = src.replace(
        "  }\n ],",
        &format!("  }},\n  {{\n   \"cell_type\": \"code\",\n   \"execution_count\": null,\n   \"id\": \"{id}\",\n   \"metadata\": {{\n    \"tags\": [\n     \"t\"\n    ]\n   }},\n   \"outputs\": [],\n   \"source\": [\n    \"y = 2\"\n   ]\n  }}\n ],"),
    );
    assert_eq!(out, want);
}

#[test]
fn a_header_edit_changes_the_metadata_only() {
    let src = "{\"cells\": [], \"metadata\": {\"kernelspec\": {\"display_name\": \"Python 3\", \"language\": \"python\", \"name\": \"python3\"}, \"hidden\": 1}, \"nbformat\": 4, \"nbformat_minor\": 4}";
    let nb = Notebook::read(src.as_bytes().to_vec()).unwrap();
    let text = nb
        .text()
        .replace("display_name: Python 3", "display_name: Py");
    let saved = nb.with_text(&text).unwrap();
    assert_eq!(
        std::str::from_utf8(saved.notebook.bytes()).unwrap(),
        src.replace("\"Python 3\"", "\"Py\"")
    );
    // a header that cannot be read leaves the metadata, and says so
    let broken = nb
        .text()
        .replace("display_name: Python 3", "display_name: [");
    let saved = nb.with_text(&broken).unwrap();
    assert_eq!(saved.notebook.bytes(), src.as_bytes());
    assert_eq!(saved.notes.len(), 1, "{:?}", saved.notes);
}

#[test]
fn refusals_are_sentences() {
    for (bytes, start) in [
        (&b"not json"[..], "This file is not a Jupyter notebook: it is not valid JSON"),
        (b"[]", "This file is not a Jupyter notebook: its JSON is not an object"),
        (b"{\"nbformat\": 3, \"nbformat_minor\": 0}", "This notebook is in nbformat 3.0"),
        (b"{\"nbformat\": 4, \"nbformat_minor\": 5, \"metadata\": {}}", "This file is not a Jupyter notebook: it has no `cells`"),
        (
            b"{\"nbformat\": 4, \"nbformat_minor\": 5, \"metadata\": {}, \"cells\": [{\"cell_type\": \"heading\", \"source\": \"\", \"metadata\": {}}]}",
            "This file is not a Jupyter notebook: its cell 1 is of an unknown type (heading)",
        ),
    ] {
        let e = Notebook::read(bytes.to_vec()).unwrap_err().to_string();
        assert!(e.starts_with(start), "{e}");
    }
    let deep = format!(
        "{{\"nbformat\": 4, \"nbformat_minor\": 5, \"cells\": [], \"metadata\": {{\"x\": {}{}}}}}",
        "[".repeat(200),
        "]".repeat(200)
    );
    assert!(
        Notebook::read(deep.into_bytes())
            .unwrap_err()
            .to_string()
            .contains("nest too deep")
    );
}

#[test]
fn outputs_are_data_to_show() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let src = format!(
        "{{\"cells\": [{{\"cell_type\": \"code\", \"execution_count\": 3, \"metadata\": {{}}, \"source\": \"x\", \"outputs\": [
            {{\"output_type\": \"stream\", \"name\": \"stdout\", \"text\": [\"a\\n\", \"b\\n\"]}},
            {{\"output_type\": \"error\", \"ename\": \"E\", \"evalue\": \"v\", \"traceback\": [\"\\u001b[31mE\\u001b[0m: v\"]}},
            {{\"output_type\": \"display_data\", \"metadata\": {{}}, \"data\": {{\"image/png\": \"{png}\", \"text/html\": [\"<b>\", \"x</b>\"], \"application/json\": {{}}}}}}
        ]}}], \"metadata\": {{}}, \"nbformat\": 4, \"nbformat_minor\": 4}}"
    );
    let nb = Notebook::read(src.into_bytes()).unwrap();
    let o = nb.outputs(0).unwrap();
    assert_eq!(o.execution_count, Some(3));
    assert_eq!(o.outputs.len(), 3);
    assert_eq!(
        o.outputs[0].reprs[0].kind,
        ReprKind::Text {
            text: "a\nb\n".into(),
            full: 4
        }
    );
    assert_eq!(
        o.outputs[1].reprs[0].kind,
        ReprKind::Text {
            text: "E: v".into(),
            full: 4
        }
    );
    assert!(matches!(o.outputs[2].reprs[0].kind, ReprKind::Image { .. }));
    assert_eq!(
        o.outputs[2].reprs[1].kind,
        ReprKind::Html {
            html: "<b>x</b>".into()
        }
    );
    assert_eq!(o.outputs[2].reprs[2].kind, ReprKind::Unshown);
    let img = nb.image(0, 2, "image/png").unwrap();
    assert!(img.starts_with(b"\x89PNG"));
    assert_eq!(o.outputs[0].hash.len(), 64);
    assert_ne!(o.outputs[0].hash, o.outputs[1].hash);
    // the same output in another notebook: the same hash
    assert_eq!(nb.outputs(0).unwrap().outputs[2].hash, o.outputs[2].hash);
}

#[test]
fn outputs_are_set_by_splicing() {
    let src = "{\n \"cells\": [\n  {\n   \"cell_type\": \"code\",\n   \"execution_count\": null,\n   \"metadata\": {},\n   \"outputs\": [],\n   \"source\": \"x\"\n  }\n ],\n \"metadata\": {},\n \"nbformat\": 4,\n \"nbformat_minor\": 4\n}\n";
    let nb = Notebook::read(src.as_bytes().to_vec()).unwrap();
    let new = nb
        .with_outputs(
            0,
            r#"[{"output_type": "stream", "name": "stdout", "text": "1\n"}]"#,
            Some(1),
        )
        .unwrap();
    assert_eq!(
        std::str::from_utf8(new.bytes()).unwrap(),
        src.replace("\"execution_count\": null", "\"execution_count\": 1").replace(
            "\"outputs\": []",
            "\"outputs\": [\n    {\n     \"output_type\": \"stream\",\n     \"name\": \"stdout\",\n     \"text\": \"1\\n\"\n    }\n   ]"
        )
    );
    assert!(nb.with_outputs(0, "{}", None).is_err());
    assert_eq!(new.text(), nb.text());
}

#[test]
fn layout_names_cells_and_their_notebook_cells() {
    let src = "{\"cells\": [{\"cell_type\": \"markdown\", \"metadata\": {}, \"source\": \"# T\"}, {\"cell_type\": \"code\", \"execution_count\": 1, \"metadata\": {}, \"outputs\": [], \"source\": \"x = 1\"}], \"metadata\": {\"kernelspec\": {\"display_name\": \"P\", \"language\": \"python\", \"name\": \"p\"}}, \"nbformat\": 4, \"nbformat_minor\": 4}";
    let nb = Notebook::read(src.as_bytes().to_vec()).unwrap();
    let text = nb.text().replace("x = 1", "x = 2");
    let l = nb.layout(&text);
    assert_eq!(l.cells.len(), 2);
    assert_eq!(&text[l.cells[0].range.clone()], "# T");
    assert_eq!(&text[l.cells[1].range.clone()], "```python\nx = 2\n```");
    assert_eq!(l.cells[1].language.as_deref(), Some("python"));
    assert_eq!(
        (l.cells[0].notebook_cell, l.cells[1].notebook_cell),
        (Some(0), Some(1))
    );
    assert!(text[l.header.clone()].starts_with("---\njupyter:"));
    assert_eq!(nb.plain_text(), "# T\n\nx = 1");
}

#[test]
fn text_notebooks_are_told_from_notes() {
    let nb = Notebook::read(
        b"{\"cells\": [], \"metadata\": {\"kernelspec\": {\"display_name\": \"P\", \"language\": \"python\", \"name\": \"p\"}}, \"nbformat\": 4, \"nbformat_minor\": 4}".to_vec(),
    )
    .unwrap();
    assert!(is_text_notebook(nb.text()));
    assert!(!is_text_notebook("---\ntitle: A note\n---\n\nText\n"));
    assert!(!is_text_notebook("# A note\n"));
    assert!(!is_text_notebook(
        "---\njupyter:\n  jupytext:\n    text_representation:\n      format_name: myst\n---\n"
    ));
    assert!(is_text_notebook(
        "---\njupyter:\n  kernelspec:\n    name: x\n---\n\n```python\nx\n```\n"
    ));
}

#[test]
fn identity_holds_where_jupytext_round_trip_does_not() {
    // cells whose text Jupytext reads otherwise: an open string swallows
    // what follows, a region marker inside a cell, a cell of form feeds
    let cells = [
        ("code", "s = '''"),
        ("markdown", "after"),
        ("markdown", "text\n<!-- #endregion -->\nmore\n\n\n"),
        ("code", "a\u{c}b\r\nc"),
        ("markdown", "    indented"),
    ];
    let body: Vec<String> = cells
        .iter()
        .enumerate()
        .map(|(k, (t, s))| {
            let mut src = String::new();
            py::json_string(&mut src, s, false);
            let extra = if *t == "code" { ", \"execution_count\": null, \"outputs\": []" } else { "" };
            format!("{{\"cell_type\": \"{t}\", \"id\": \"c{k}\", \"metadata\": {{}}, \"source\": {src}{extra}}}")
        })
        .collect();
    let src = format!(
        "{{\"cells\": [{}], \"metadata\": {{}}, \"nbformat\": 4, \"nbformat_minor\": 5}}",
        body.join(", ")
    );
    let nb = Notebook::read(src.clone().into_bytes()).unwrap();
    assert!(!faithful(&nb.metadata, &logical(&nb)));
    assert_eq!(
        nb.with_text(nb.text()).unwrap().notebook.bytes(),
        src.as_bytes()
    );
    // a cell added at the very start: everything after is kept
    let text = nb
        .text()
        .replacen("\n\n", "\n\n```python\nnew = 1\n```\n\n", 1);
    let saved = nb.with_text(&text).unwrap();
    assert_eq!(saved.notebook.len(), cells.len() + 1);
    for (k, cell) in cells.iter().enumerate() {
        assert_eq!(saved.notebook.cell(k + 1).unwrap().1, cell.1);
    }
}

#[test]
fn large_dictionaries_stay_linear() {
    // 50,000 keys in the notebook's metadata (all shown in the header) and
    // in a cell's: reading, the text, and a save that changes both stay
    // linear (quadratic would be billions of steps here)
    let n = 50_000;
    let keys: Vec<String> = (0..n).map(|k| format!("k{k}")).collect();
    let meta: String = keys
        .iter()
        .map(|k| format!("\"{k}\": 1"))
        .collect::<Vec<_>>()
        .join(", ");
    let src = format!(
        "{{\"cells\": [{{\"cell_type\": \"code\", \"execution_count\": null, \"metadata\": {{{meta}}}, \"outputs\": [], \"source\": \"x\"}}], \"metadata\": {{{meta}, \"jupytext\": {{\"notebook_metadata_filter\": \"all\"}}}}, \"nbformat\": 4, \"nbformat_minor\": 4}}"
    );
    let t = std::time::Instant::now();
    let nb = Notebook::read(src.into_bytes()).unwrap();
    let text = nb
        .text()
        .replacen("k1: 1", "k1: 2", 1)
        .replacen("k1=1", "k1=2", 1);
    let saved = nb.with_text(&text).unwrap();
    assert!(saved.changed);
    assert_eq!(
        py::get(&saved.notebook.metadata, "k1"),
        Some(&Val::Int("2".into()))
    );
    assert_eq!(
        py::get(&saved.notebook.cells[0].cell.metadata, "k1"),
        Some(&Val::Int("2".into()))
    );
    assert!(t.elapsed().as_secs() < 60, "{:?}", t.elapsed());
    // a fence line made to be slow to read: read in linear time
    let line = format!("```python {}\nx\n```\n", "k=\"".repeat(200_000));
    let t = std::time::Instant::now();
    let r = jupytext::read(&line, None);
    assert_eq!(r.cells.len(), 1);
    let line = format!("```python {}\nx\n```\n", "k=1".repeat(200_000));
    let r2 = jupytext::read(&line, None);
    assert_eq!(r2.cells.len(), 1);
    assert!(t.elapsed().as_secs() < 30, "{:?}", t.elapsed());
}

#[test]
fn cell_options_are_read_as_jupytext_reads_them() {
    // `tests/notebook/cases/options.json`: Jupytext's `text_to_metadata`
    // of each (made by `make.py`)
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/notebook/cases/options.json"
    );
    let cases = json::loads(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut n = 0;
    for case in cases.as_list().unwrap() {
        let m = case.as_map().unwrap();
        let text = py::get(m, "text").unwrap().as_str().unwrap();
        let allow_title = matches!(py::get(m, "allow_title"), Some(Val::Bool(true)));
        let (lang, meta) = meta::text_to_metadata(text, allow_title);
        assert_eq!(
            lang,
            py::get(m, "language").unwrap().as_str().unwrap(),
            "{text:?}"
        );
        let want = py::get(m, "metadata").unwrap().as_map().unwrap();
        assert_eq!(Val::Map(meta.clone()), Val::Map(want.clone()), "{text:?}");
        let order: Vec<&str> = meta.iter().map(|(k, _)| k.as_str()).collect();
        let want_order: Vec<&str> = want.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(order, want_order, "{text:?}");
        n += 1;
    }
    assert!(n >= 35);
}

/// A first raw cell that is a YAML block holding a
/// line that begins `<!--`. Jupytext writes it into the header, whose
/// reader then takes the header for one hidden in an HTML comment and
/// reads on, past the header's `---`, to a line holding `-->`: every cell
/// after it was swallowed into the header, and the text put back gave the
/// raw cell alone. Panda writes such a cell as a raw cell.
#[test]
fn a_front_matter_that_would_swallow_the_cells_is_a_raw_cell() {
    // the property test's counterexample (seed 2717563409242554358)
    let c = random_case(2717563409242554358, false);
    let nb = Notebook::read(c.bytes.clone()).unwrap();
    assert_eq!(
        nb.put_back(nb.text()).unwrap().notebook.bytes(),
        &c.bytes[..]
    );
    // its smallest form
    let cell = |kind, source: &str| Cell {
        kind,
        source: source.into(),
        metadata: vec![],
    };
    let cells = [
        cell(CellType::Raw, "---\n<!--\n---"),
        cell(CellType::Markdown, "a"),
        cell(CellType::Code, "x = 1"),
    ];
    let st = FileStyle {
        unit: Some(" "),
        nl: "\n",
        final_nl: true,
        shuffle: false,
        ascii: false,
        source_string: false,
        unknown_keys: false,
        ids: true,
    };
    let bytes = file_of(&mut Rng(1), &cells, Some("python"), &st);
    let nb = Notebook::read(bytes.clone()).unwrap();
    assert!(!nb.written.first_cell_in_header);
    assert!(
        nb.text().ends_with(
            "---\n\n<!-- #raw -->\n---\n<!--\n---\n<!-- #endraw -->\n\na\n\n```python\nx = 1\n```\n"
        ),
        "{}",
        nb.text()
    );
    assert_eq!(nb.put_back(nb.text()).unwrap().notebook.bytes(), &bytes[..]);
    // an edit keeps every cell
    let saved = nb.with_text(&nb.text().replace("\na\n", "\nb\n")).unwrap();
    let got: Vec<(CellType, &str)> = (0..saved.notebook.len())
        .map(|k| saved.notebook.cell(k).unwrap())
        .collect();
    assert_eq!(
        got,
        [
            (CellType::Raw, "---\n<!--\n---"),
            (CellType::Markdown, "b"),
            (CellType::Code, "x = 1")
        ]
    );
    // a front matter that the header reads as itself stays in the header
    let mut plain = cells.clone();
    plain[0].source = "---\ntitle: T\n---".into();
    let nb = Notebook::read(file_of(&mut Rng(1), &plain, Some("python"), &st)).unwrap();
    assert!(nb.written.first_cell_in_header);
    assert!(nb.text().starts_with("---\ntitle: T\njupyter:\n"));
}

/// The same confusion looked for around it: lines that mislead Jupytext's
/// header reader, in a raw, Markdown or code cell, first or last, with
/// `\n` or `\r\n`, with and without a final line break, in a file of
/// either line break: the text put back gives the bytes, and an edit of
/// another cell keeps it wherever Jupytext's reading of the text is the
/// notebook's cells.
#[test]
fn header_lines_in_any_cell_are_kept() {
    let sources = [
        "---\n<!--\n---",
        "---\n<!-- #region -->\n---",
        "---\n<!-- #endregion -->\nx: 1\n---",
        "---\n<!--\n-->\n---",
        "---\nx: 1 <!-- -->\n---",
        "---\na\n---\nb\n---",
        "---\njupyter:\n---",
        "---\njupyter:\n  kernelspec:\n    name: k\n---",
        "---\n   \n<!-- #endregion -->\n\\\n'''\n```R\n%%\n---",
        "<!--\n---\n---",
        "---\n---",
        "---\n...",
    ];
    let cell = |kind, source: &str| Cell {
        kind,
        source: source.into(),
        metadata: vec![],
    };
    let (mut n, mut edits) = (0, 0);
    for src in sources {
        for kind in [CellType::Raw, CellType::Markdown, CellType::Code] {
            for first in [true, false] {
                for crlf in [false, true] {
                    for final_nl in [false, true] {
                        for file_nl in ["\n", "\r\n"] {
                            let mut source = src.to_string();
                            if final_nl {
                                source.push('\n');
                            }
                            if crlf {
                                source = source.replace('\n', "\r\n");
                            }
                            let mut cells = vec![
                                cell(CellType::Code, "x = 1"),
                                cell(CellType::Markdown, "a"),
                                cell(CellType::Code, "y = 2"),
                            ];
                            let at = if first { 0 } else { 3 };
                            cells.insert(at, cell(kind, &source));
                            let st = FileStyle {
                                unit: Some(" "),
                                nl: file_nl,
                                final_nl: true,
                                shuffle: false,
                                ascii: false,
                                source_string: false,
                                unknown_keys: false,
                                ids: true,
                            };
                            let bytes = file_of(&mut Rng(3), &cells, Some("python"), &st);
                            let nb = Notebook::read(bytes.clone()).unwrap();
                            let what = format!(
                                "{kind:?} {src:?} first={first} crlf={crlf} final={final_nl}"
                            );
                            let saved = nb.put_back(nb.text()).unwrap();
                            assert_eq!(saved.notebook.bytes(), &bytes[..], "{what}");
                            // the cell farthest from it edited
                            let (from, to) = if first {
                                ("y = 2", "y = 3")
                            } else {
                                ("x = 1", "x = 0")
                            };
                            let text = nb.text().replacen(from, to, 1);
                            // (an edit inside cells the reading merges is
                            // refused: below, where it does not)
                            let new = match nb.with_text(&text) {
                                Ok(saved) => saved.notebook,
                                Err(NotebookError::Misread { .. }) => {
                                    assert!(
                                        (0..nb.base.blocks.len()).any(|b| !nb.read_alike(b)),
                                        "{what}"
                                    );
                                    nb.clone()
                                }
                                Err(e) => panic!("{what}: {e}"),
                            };
                            // a raw cell first is now read as itself; elsewhere
                            // an edit keeps the cells where Jupytext's reading
                            // is the notebook's cells (an unclosed `'''` or a
                            // fence opened in a cell swallows the cells after
                            // it: DESIGN's rule 2 and its limits)
                            // (`\r\n` is a line break in the text: compared as `\n`)
                            let lf: Vec<Cell> = logical(&nb)
                                .into_iter()
                                .map(|mut c| {
                                    c.source = c.source.replace("\r\n", "\n");
                                    c
                                })
                                .collect();
                            let faithful = faithful(&nb.metadata, &lf);
                            // (a front matter's final line break is not in the
                            // header: kept by rule 2, not read)
                            if first && kind == CellType::Raw && !final_nl {
                                assert!(faithful, "{what}\n{}", nb.text());
                            }
                            if faithful {
                                assert_eq!(new.len(), 4, "{what}\n{}", nb.text());
                                assert_eq!(
                                    new.cell(at).unwrap(),
                                    (kind, source.as_str()),
                                    "{what}"
                                );
                                edits += 1;
                            }
                            n += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(n, sources.len() * 3 * 2 * 2 * 2 * 2);
    assert!(edits >= n * 9 / 10, "{edits} of {n}");
}

/// The two shapes of a misread run as notebooks of five cells:
/// `x = 1`, the cell that misleads the reading, a Markdown cell, two code
/// cells (every code cell has an output). Shape 1: a code cell holding an
/// unclosed `'''` (the reading runs its fence on to the end). Shape 2: a
/// Markdown cell holding a code fence after an early `<!-- #endregion -->`.
fn misread_notebook(shape: u8) -> (Vec<Cell>, Vec<u8>) {
    let cell = |kind, source: &str| Cell {
        kind,
        source: source.into(),
        metadata: vec![],
    };
    let culprit = match shape {
        1 => cell(CellType::Code, "s = '''\nmore"),
        _ => cell(CellType::Markdown, "a\n<!-- #endregion -->\n```python\nb"),
    };
    let cells = vec![
        cell(CellType::Code, "x = 1"),
        culprit,
        cell(CellType::Markdown, "between"),
        cell(CellType::Code, "y = 2"),
        cell(CellType::Code, "z = 3"),
    ];
    let st = FileStyle {
        unit: Some(" "),
        nl: "\n",
        final_nl: true,
        shuffle: false,
        ascii: false,
        source_string: false,
        unknown_keys: false,
        ids: true,
    };
    let bytes = file_of(&mut Rng(1), &cells, Some("python"), &st);
    (cells, bytes)
}

/// Whether `new` holds every cell of `old` but `except`, byte for byte (so
/// their outputs too), in order.
fn keeps_cells(old: &Notebook, new: &Notebook, except: &[usize]) -> bool {
    let (ob, nb) = (cell_bytes(old), cell_bytes(new));
    let mut at = 0;
    for (k, b) in ob.iter().enumerate() {
        if except.contains(&k) {
            continue;
        }
        match nb[at..].iter().position(|x| x == b) {
            Some(p) => at += p + 1,
            None => return false,
        }
    }
    true
}

/// Whether every cell of `old` but `except` is followed into `saved`, in
/// order, with its kind, its source (but for blank lines and spaces at its
/// ends, which the reading gives a cell as its neighbours' markers say) and
/// its outputs' bytes; a blank cell with no outputs may go or move (it
/// holds nothing: the reading takes it for blank lines between others,
/// and blank cells are twins, which the matching may swap).
fn follows_cells(old: &Notebook, saved: &Saved, except: &[usize]) -> bool {
    let new = &saved.notebook;
    let outputs = |nb: &Notebook, k: usize| {
        nb.cell_nodes()[k]
            .get("outputs")
            .map(|n| nb.bytes[n.start..n.end].to_vec())
    };
    let mut at = 0;
    for k in 0..old.len() {
        let blank = old.cell(k).unwrap().1.trim().is_empty()
            && old.outputs(k).is_none_or(|o| o.outputs.is_empty());
        if except.contains(&k) || blank {
            continue;
        }
        let Some(p) = saved.from.iter().position(|f| *f == Some(k)) else {
            return false;
        };
        let (ok, os) = old.cell(k).unwrap();
        let (nk, ns) = new.cell(p).unwrap();
        if p < at || ok != nk || os.trim() != ns.trim() || outputs(old, k) != outputs(new, p) {
            return false;
        }
        at = p;
    }
    true
}

/// An edit inside cells the reading merges is
/// refused, nothing written. Before, the save wrote what the reading
/// showed: shape 1, the five cells became two (`x = 1`, and one code cell
/// holding the text of cells 2 to 5), the outputs of `y = 2` and `z = 3`
/// gone; shape 2, `y = 2` became a Markdown cell holding the text of the
/// last two cells, both their outputs gone.
#[test]
fn an_edit_inside_cells_read_as_one_is_refused() {
    for shape in [1, 2] {
        let (cells, bytes) = misread_notebook(shape);
        let nb = Notebook::read(bytes.clone()).unwrap();
        assert!(!faithful(&nb.metadata, &cells));
        // an edit inside the merged cells: refused, in words
        let text = nb.text().replace("between", "between, edited");
        let e = nb.with_text(&text).unwrap_err();
        assert_eq!(
            e,
            NotebookError::Misread {
                first: 1,
                last: 4,
                read_as: if shape == 1 { 1 } else { 3 },
                line: if shape == 1 { "s = '''" } else { "a" }.into(),
            },
            "shape {shape}"
        );
        let words = e.to_string();
        assert!(
            words.starts_with("Panda reads its cells 2 to 5 as "),
            "{words}"
        );
        assert!(
            words.contains("the notebook on disk is unchanged"),
            "{words}"
        );
        assert!(
            words.contains("first make cell 2 read as itself"),
            "{words}"
        );
        // so are an edit in the cell that misleads, one in the last cell,
        // and one swallowed cell removed (its neighbours' text is there)
        for (from, to) in [
            ("more", "more!"),
            ("b\n", "c\n"),
            ("z = 3", "z = 4"),
            ("between\n\n", ""),
        ] {
            if let Some(t) = nb
                .text()
                .find(from)
                .map(|_| nb.text().replacen(from, to, 1))
            {
                assert!(
                    matches!(nb.with_text(&t), Err(NotebookError::Misread { .. })),
                    "shape {shape}: {from:?}"
                );
            }
        }
        // an edit before them saves, every other cell and output kept
        let saved = nb.with_text(&nb.text().replace("x = 1", "x = 0")).unwrap();
        assert_eq!(saved.notebook.len(), 5);
        assert_eq!(saved.notebook.cell(0).unwrap().1, "x = 0");
        assert!(keeps_cells(&nb, &saved.notebook, &[0]), "shape {shape}");
        // the merged cells removed, all of them: saved (the person's edit)
        let start = nb
            .text()
            .find(if shape == 1 {
                "```python\ns = '''"
            } else {
                "<!-- #region -->"
            })
            .unwrap();
        let saved = nb.with_text(nb.text()[..start].trim_end()).unwrap();
        assert_eq!(saved.notebook.len(), 1, "shape {shape}");
        assert!(keeps_cells(&nb, &saved.notebook, &[1, 2, 3, 4]));
    }
}

/// An edit that repairs the cell (closes the `'''`, or takes the stray
/// marker away) is saved: the reading sees the cells one by one again, and
/// every cell and output is kept; an edit inside made with it is saved too.
#[test]
fn an_edit_that_repairs_the_cell_is_saved() {
    // shape 1: the `'''` closed
    let (_, bytes) = misread_notebook(1);
    let nb = Notebook::read(bytes).unwrap();
    let repaired = nb.text().replacen("more\n```", "more\n'''\n```", 1);
    let saved = nb.with_text(&repaired).unwrap();
    assert_eq!(saved.notebook.len(), 5);
    assert_eq!(saved.notebook.cell(1).unwrap().1, "s = '''\nmore\n'''");
    assert!(keeps_cells(&nb, &saved.notebook, &[1]));
    for k in [0, 1, 3, 4] {
        assert_eq!(
            saved.notebook.outputs(k).unwrap().outputs.len(),
            1,
            "cell {k}"
        );
    }
    assert_eq!(saved.from, (0..5).map(Some).collect::<Vec<_>>());
    // and from there on, the notebook reads as itself: any edit saves
    let again = saved
        .notebook
        .with_text(&repaired.replace("between", "between, edited"))
        .unwrap();
    assert_eq!(again.notebook.cell(2).unwrap().1, "between, edited");
    assert!(keeps_cells(&saved.notebook, &again.notebook, &[2]));
    // the repair and an edit inside in one save
    let both = repaired.replace("between", "between, edited");
    let saved = nb.with_text(&both).unwrap();
    assert_eq!(saved.notebook.len(), 5);
    assert_eq!(saved.notebook.cell(2).unwrap().1, "between, edited");
    assert!(keeps_cells(&nb, &saved.notebook, &[1, 2]));

    // shape 2: the early `<!-- #endregion -->` taken away
    let (_, bytes) = misread_notebook(2);
    let nb = Notebook::read(bytes).unwrap();
    let repaired = nb.text().replacen("a\n<!-- #endregion -->\n", "a\n", 1);
    let saved = nb.with_text(&repaired).unwrap();
    assert_eq!(saved.notebook.len(), 5);
    assert_eq!(saved.notebook.cell(1).unwrap().1, "a\n```python\nb");
    assert!(keeps_cells(&nb, &saved.notebook, &[1]));
    // the fence it opens closed instead, the stray marker left: the
    // reading then puts that marker into the next cell, which the person
    // did not touch; refused too
    let closed = nb
        .text()
        .replacen("b\n<!-- #endregion -->", "b\n```\n<!-- #endregion -->", 1);
    assert!(matches!(
        nb.with_text(&closed),
        Err(NotebookError::Misread { first: 1, .. })
    ));
}

/// A Markdown cell holding a fence of its own (the
/// notebook reads as itself), then a code cell with outputs. An edit that
/// removes the fence's opening line makes its closing line open one, which
/// the code cell's own closing fence closes: the reading takes the code cell
/// into the Markdown cell. Before, the save wrote that, the code cell and
/// its outputs gone (after the server's long pause; at once for a Markdown
/// cell, the hunt's seed). Now it is refused, in words; removing the code
/// cell, closing the fence again, or joining two cells by removing the
/// lines between them still saves.
#[test]
fn a_cell_an_edit_runs_into_is_refused() {
    let cell = |kind, source: &str| Cell {
        kind,
        source: source.into(),
        metadata: vec![],
    };
    let cells = vec![
        cell(CellType::Markdown, "```\nx\n```"),
        cell(CellType::Code, "y = 1"),
        cell(CellType::Markdown, "z"),
        cell(CellType::Markdown, "w"),
    ];
    let st = FileStyle {
        unit: Some(" "),
        nl: "\n",
        final_nl: true,
        shuffle: false,
        ascii: false,
        source_string: false,
        unknown_keys: false,
        ids: true,
    };
    let nb = Notebook::read(file_of(&mut Rng(1), &cells, Some("python"), &st)).unwrap();
    assert!((0..nb.base.blocks.len()).all(|b| nb.read_alike(b)));
    assert_eq!(nb.outputs(1).unwrap().outputs.len(), 1);
    let text = nb.text();
    // the fence's opening line removed: refused, naming the code cell
    let opened = text.replacen("```\nx\n", "x\n", 1);
    let e = nb.with_text(&opened).unwrap_err();
    assert_eq!(
        e,
        NotebookError::Joined {
            cell: 1,
            line: "y = 1".into()
        }
    );
    assert!(e.waits());
    let words = e.to_string();
    assert!(
        words.starts_with("Panda reads its cell 2 (\u{201c}y = 1\u{201d}) as part of another cell"),
        "{words}"
    );
    assert!(
        words.contains("the notebook on disk is unchanged"),
        "{words}"
    );
    // a fence typed and left open at the end of a cell: refused the same way
    let typed = text.replacen("\nz\n", "\nz\n```\n", 1);
    assert!(matches!(
        nb.with_text(&typed),
        Err(NotebookError::Joined { cell: 3, .. })
    ));
    // the code cell removed, with the blank line after it: saved, and
    // the cell after it joined to the one before, as the text shows (the
    // edit removed what separated them)
    let removed = text.replacen("```python\ny = 1\n```\n\n", "", 1);
    let saved = nb.with_text(&removed).unwrap();
    assert_eq!(saved.notebook.len(), 2);
    assert_eq!(saved.notebook.cell(0).unwrap().1, "```\nx\n```\n\nz");
    assert_eq!(saved.notebook.cell(1).unwrap().1, "w");
    // that with the fence's opening line removed too: the fence then runs
    // on to the end of the text, over cells the edit did not reach (which
    // is named depends on how the line diff pairs the fences): refused
    let both = removed.replacen("```\nx\n", "x\n", 1);
    assert!(matches!(
        nb.with_text(&both),
        Err(NotebookError::Joined { cell: 2 | 3, .. })
    ));
    // the fence closed again in the same edit: saved, every cell kept
    let closed = opened.replacen("x\n```\n", "x\n```\n\n```\n", 1);
    let saved = nb.with_text(&closed).unwrap();
    assert_eq!(saved.notebook.len(), 4);
    assert!(keeps_cells(&nb, &saved.notebook, &[0]));
    // two Markdown cells joined by removing the blank lines between them
    let joined = text.replacen("z\n\n\nw", "z\nw", 1);
    assert_ne!(joined, text);
    let saved = nb.with_text(&joined).unwrap();
    assert_eq!(saved.notebook.len(), 3);
    assert_eq!(saved.notebook.cell(2).unwrap().1, "z\nw");
}

/// A seed, reduced: two Markdown cells `> quote` (the second
/// with a line break at its end), the second's text replaced by a region.
/// The first's lines now read as `> quote` with a line break, the second's
/// source exactly, so Jupytext's matching gives them to the second cell and
/// leaves the first out; its text is saved all the same (as `--update`
/// would), so the save is not refused: no fence is open. Rule 11 as first
/// built refused it, telling the person to close what was not open.
#[test]
fn a_twin_matched_by_jupytext_is_not_refused_as_joined() {
    let cell = |kind, source: &str| Cell {
        kind,
        source: source.into(),
        metadata: vec![],
    };
    let cells = vec![
        cell(CellType::Code, "x = 1"),
        cell(CellType::Markdown, "> quote"),
        cell(CellType::Markdown, "> quote\n"),
        cell(CellType::Raw, "r"),
    ];
    let st = FileStyle {
        unit: Some(" "),
        nl: "\n",
        final_nl: true,
        shuffle: false,
        ascii: false,
        source_string: false,
        unknown_keys: false,
        ids: true,
    };
    let nb = Notebook::read(file_of(&mut Rng(1), &cells, Some("python"), &st)).unwrap();
    let range = nb.written.chunks[2].1.clone();
    let mut lines: Vec<String> = py::splitlines(nb.text())
        .iter()
        .map(|l| l.to_string())
        .collect();
    lines.splice(
        range,
        ["<!-- #region -->", "print(beta)", "<!-- #endregion -->"].map(String::from),
    );
    let text = lines.join("\n") + "\n";
    let saved = nb.with_text(&text).unwrap();
    let got: Vec<(CellType, String)> = (0..saved.notebook.len())
        .map(|k| {
            let (kind, src) = saved.notebook.cell(k).unwrap();
            (kind, src.trim().to_string())
        })
        .collect();
    assert_eq!(
        got,
        [
            (CellType::Code, "x = 1".to_string()),
            (CellType::Markdown, "> quote".to_string()),
            (CellType::Markdown, "print(beta)".to_string()),
            (CellType::Raw, "r".to_string()),
        ]
    );
    assert_eq!(saved.from[0], Some(0));
    assert_eq!(saved.from[3], Some(3));
    // the same edit and a fence typed after it, left open: refused, the
    // raw cell read into it
    let open = text.replacen("<!-- #endregion -->\n", "<!-- #endregion -->\n\n```\n", 1);
    assert!(matches!(
        nb.with_text(&open),
        Err(NotebookError::Joined { cell: 3, .. })
    ));
}

/// Two Markdown cells, the second `x` then
/// an indented line. Removing `x` makes the second begin, after the blank
/// lines between cells, with an indented line, which Jupytext's reading
/// takes for an indented code block continuing the first cell. Before, the
/// save wrote the first cell with the second's text and dropped the
/// second, in silence; the edit did not touch the first. Now it is
/// refused, in words; the second cell removed whole, or written in a
/// region (which holds an indented first line), saves.
#[test]
fn a_cell_another_runs_into_is_not_rewritten() {
    let cell = |kind, source: &str| Cell {
        kind,
        source: source.into(),
        metadata: vec![],
    };
    let cells = vec![
        cell(CellType::Markdown, "a"),
        cell(CellType::Markdown, "x\n    y"),
        cell(CellType::Code, "z = 1"),
    ];
    let st = FileStyle {
        unit: Some(" "),
        nl: "\n",
        final_nl: true,
        shuffle: false,
        ascii: false,
        source_string: false,
        unknown_keys: false,
        ids: true,
    };
    let nb = Notebook::read(file_of(&mut Rng(1), &cells, Some("python"), &st)).unwrap();
    assert!((0..nb.base.blocks.len()).all(|b| nb.read_alike(b)));
    let text = nb.text();
    assert!(text.contains("a\n\n\nx\n    y\n"), "{text}");
    let e = nb
        .with_text(&text.replacen("x\n    y", "    y", 1))
        .unwrap_err();
    assert_eq!(
        e,
        NotebookError::Rewritten {
            cell: 0,
            line: "a".into()
        }
    );
    assert!(e.waits());
    let words = e.to_string();
    assert!(
        words.starts_with(
            "Panda reads lines of another cell as part of its cell 1 (\u{201c}a\u{201d})"
        ),
        "{words}"
    );
    assert!(
        words.contains("the notebook on disk is unchanged"),
        "{words}"
    );
    // the second cell removed whole: saved
    let saved = nb.with_text(&text.replacen("\n\nx\n    y", "", 1)).unwrap();
    assert_eq!(saved.notebook.len(), 2);
    assert_eq!(saved.notebook.cell(0).unwrap().1.trim(), "a");
    assert_eq!(saved.notebook.cell(1).unwrap().1, "z = 1");
    assert_eq!(saved.notebook.outputs(1).unwrap().outputs.len(), 1);
    // written in a region: saved, as typed
    let region = text.replacen(
        "x\n    y",
        "<!-- #region -->\n    y\n<!-- #endregion -->",
        1,
    );
    let saved = nb.with_text(&region).unwrap();
    assert_eq!(saved.notebook.len(), 3);
    assert_eq!(saved.notebook.cell(1).unwrap().1, "    y");
    assert_eq!(saved.notebook.cell(0).unwrap().1.trim(), "a");
    assert_eq!(saved.notebook.outputs(2).unwrap().outputs.len(), 1);
}

/// Lines that make Jupytext's reading take a cell's neighbours into it:
/// strings and fences left open, region and raw
/// markers out of place, an HTML comment left open.
const CONFUSING: &[&str] = &[
    "'''",
    "s = '''",
    "\"\"\"",
    "x = \"\"\"",
    "```",
    "```python",
    "````",
    "~~~",
    "<!-- #region -->",
    "<!-- #endregion -->",
    "<!-- #raw -->",
    "<!-- #endraw -->",
    "<!-- #endregion -->\n```python",
    "<!-- #endregion -->\n```",
    "<!--",
    "-->",
];

/// A notebook of clean cells (some hostile), a confusing line put into
/// about a third of them, in a random style.
fn confusing_case(seed: u64) -> (Vec<Cell>, Vec<u8>) {
    let mut r = Rng(seed | 1);
    let n = 1 + r.below(8);
    let mut cells: Vec<Cell> = (0..n)
        .map(|_| {
            let hostile = r.chance(0.15);
            random_cell(&mut r, !hostile)
        })
        .collect();
    for c in &mut cells {
        if r.chance(0.35) {
            let mut lines: Vec<String> = py::splitlines(&c.source)
                .into_iter()
                .map(str::to_string)
                .collect();
            let at = r.below(lines.len() + 1);
            lines.insert(at, r.pick(CONFUSING).to_string());
            c.source = lines.join("\n");
        }
    }
    let kernel = *r.pick(&[Some("python"), Some("python"), Some("R"), None]);
    let style = random_style(&mut r);
    let bytes = file_of(&mut r, &cells, kernel, &style);
    (cells, bytes)
}

/// How lines of a text read, after a plain code cell (and before one, with
/// `post`): the cells' kinds and sources, the plain ones included.
fn reads_as(meta: &Map, lines: &[String], post: bool) -> Vec<(CellType, String)> {
    let after = if post {
        "\n\n```python\npost = 0\n```"
    } else {
        ""
    };
    let text = format!("```python\npre = 0\n```\n\n{}{after}\n", lines.join("\n"));
    jupytext::read(&text, Some(meta))
        .cells
        .into_iter()
        .map(|c| (c.cell.kind, c.cell.source))
        .collect()
}

/// One cell of `nb` edited in its text as a person would, in place (a line
/// of it replaced, inserted or removed, with clean lines; or all of them
/// replaced): the cell and the text. Not when the edit brings confusion of
/// its own (its lines, alone or with their neighbours' text, read as their
/// cells before and no longer do: a fence or a string left open, a Markdown
/// cell joined to the next by the blank line that sufficed after a marker,
/// as a person typing would; the long pause of a save that drops outputs
/// is for those, DESIGN's "A save that would take outputs away waits"), nor
/// when it makes
/// the cell a twin of another or leaves it empty (a cell removed: Jupytext's
/// matching then takes it for a new one, and its blank lines join a
/// neighbour; `cells_inserted_removed_moved` removes cells).
fn one_cell_edit(seed: u64, nb: &Notebook) -> Option<(usize, String)> {
    let mut r = Rng(seed.rotate_left(11) | 1);
    if nb.written.chunks.is_empty() {
        return None;
    }
    // (a front matter in the header is not a chunk: a header edit is not
    // this property's)
    let (i, range) = nb.written.chunks[r.below(nb.written.chunks.len())].clone();
    let all: Vec<String> = py::splitlines(nb.text())
        .into_iter()
        .map(str::to_string)
        .collect();
    let old = all[range.clone()].to_vec();
    let kind = nb.cells[i].cell.kind;
    let wrapped = old.len() >= 2 && (kind == CellType::Code || old[0].starts_with("<!-- #"));
    let inner = if wrapped {
        1..old.len() - 1
    } else {
        0..old.len()
    };
    let mut new = old.clone();
    let n = inner.len();
    match r.below(4) {
        0 if n > 0 => new[inner.start + r.below(n)] = r.pick(CLEAN).to_string(),
        1 => new.insert(inner.start + r.below(n + 1), r.pick(CLEAN).to_string()),
        2 if n > 0 => {
            new.remove(inner.start + r.below(n));
        }
        _ => {
            new.splice(
                inner.clone(),
                clean_source(&mut r).lines().map(str::to_string),
            );
        }
    }
    let emptied = new[inner.start..new.len() - (old.len() - inner.end)]
        .iter()
        .all(|l| py::strip(l).is_empty());
    let mut edited = all.clone();
    edited.splice(range.clone(), new.clone());
    // the cell with its neighbours: from the one before to the one after
    let c = nb.written.chunks.iter().position(|(k, _)| *k == i).unwrap();
    let from = if c > 0 {
        nb.written.chunks[c - 1].1.start
    } else {
        range.start
    };
    let to = nb
        .written
        .chunks
        .get(c + 1)
        .map_or(range.end, |(_, r)| r.end);
    let around = 1 + usize::from(c > 0) + usize::from(c + 1 < nb.written.chunks.len());
    let grown = new.len() as isize - old.len() as isize;
    let new_to = (to as isize + grown) as usize;
    // (the neighbours' lines end the text: nothing after them)
    let last = c + 2 >= nb.written.chunks.len();
    // read as their cells before (the one before the window, the window's
    // n, the one after), and after the edit no longer: another count,
    // another kind, or a source changed other than the edited cell's
    let confusing = |before: &[String], after: &[String], n: usize, at: usize, post: bool| {
        let m = n + 1 + usize::from(post);
        let (b, a) = (
            reads_as(&nb.metadata, before, post),
            reads_as(&nb.metadata, after, post),
        );
        b.len() == m
            && b[0].1 == "pre = 0"
            && (!post || b[m - 1].1 == "post = 0")
            && (a.len() != m
                || b.iter()
                    .zip(&a)
                    .enumerate()
                    .any(|(k, (x, y))| x.0 != y.0 || (k != at + 1 && x.1 != y.1)))
    };
    if emptied
        || new == old
        || confusing(&old, &new, 1, 0, true)
        || confusing(
            &all[from..to],
            &edited[from..new_to],
            around,
            usize::from(c > 0),
            !last,
        )
    {
        return None;
    }
    // no twin: the edited source is no other cell's, in the file or as the
    // notebook's own text reads (Jupytext's matching takes a twin's place)
    let body = black_invariant(&new[inner.start..new.len() - (old.len() - inner.end)].join("\n"));
    let twin = nb
        .cells
        .iter()
        .enumerate()
        .filter(|(k, _)| *k != i)
        .map(|(_, c)| &c.cell.source)
        .chain(nb.base.reading.cells.iter().map(|c| &c.cell.source))
        .any(|src| black_invariant(src) == body);
    // nor twins among the others (they may change places, Jupytext's
    // matching: DESIGN's "Twins")
    let mut all_sources: Vec<String> = nb
        .cells
        .iter()
        .map(|c| black_invariant(&c.cell.source))
        .filter(|s| !s.is_empty())
        .collect();
    let n = all_sources.len();
    all_sources.sort();
    all_sources.dedup();
    if twin || all_sources.len() != n {
        return None;
    }
    let mut text = edited.join("\n");
    text.push('\n');
    // nor twins among the cells the edited text reads as (an edited line
    // read as a cell of its own, the same as another cell, takes that
    // cell's place in the matching)
    let mut read: Vec<String> = jupytext::read(&text, Some(&nb.metadata))
        .cells
        .iter()
        .map(|c| black_invariant(&c.cell.source))
        .filter(|s| !s.is_empty())
        .collect();
    let n = read.len();
    read.sort();
    read.dedup();
    if read.len() != n {
        return None;
    }
    Some((i, text))
}

/// The property `cells_inserted_removed_moved` for one seed (rejected when
/// the seed gives no case to try).
fn moved_holds(seed: u64, what: u8) -> Result<(), TestCaseError> {
    let c = random_case(seed, true);
    let nb = Notebook::read(c.bytes.clone()).unwrap();
    let mut r = Rng(seed.rotate_left(29) | 1);
    let mut cells = logical(&nb);
    let header_cell = nb.written.first_cell_in_header;
    let lo = usize::from(header_cell);
    let mut origin: Vec<Option<usize>> = (0..cells.len()).map(Some).collect();
    match what {
        0 => {
            let at = lo + r.below(cells.len() + 1 - lo);
            let mut new = random_cell(&mut r, true);
            new.metadata.clear();
            cells.insert(at, new);
            origin.insert(at, None);
        }
        1 => {
            prop_assume!(cells.len() > lo);
            let at = lo + r.below(cells.len() - lo);
            cells.remove(at);
            origin.remove(at);
        }
        _ => {
            prop_assume!(cells.len() >= lo + 2);
            let from = lo + r.below(cells.len() - lo);
            let to = lo + r.below(cells.len() - lo);
            let cell = cells.remove(from);
            cells.insert(to, cell);
            let o = origin.remove(from);
            origin.insert(to, o);
        }
    }
    prop_assume!(faithful(&nb.metadata, &logical(&nb)) && faithful(&nb.metadata, &cells));
    // a duplicate's twin may take its place (Jupytext's matching)
    let mut sources: Vec<String> = cells
        .iter()
        .chain(c.cells.iter())
        .map(|c| black_invariant(&c.source))
        .collect();
    sources.sort();
    sources.dedup();
    prop_assume!(sources.len() == distinct_count(&c.cells, &cells));
    let saved = nb.with_text(&text_for(&nb, &cells)).unwrap();
    let new = &saved.notebook;
    let got: Vec<(CellType, &str)> = new
        .cells
        .iter()
        .map(|c| (c.cell.kind, c.cell.source.as_str()))
        .collect();
    let want: Vec<(CellType, &str)> = cells.iter().map(|c| (c.kind, c.source.as_str())).collect();
    prop_assert_eq!(got, want);
    // each cell followed to where it went, a new one to none
    prop_assert_eq!(&saved.from, &origin);
    let (old_b, new_b) = (cell_bytes(&nb), cell_bytes(new));
    for (k, o) in origin.iter().enumerate() {
        if let Some(o) = o {
            same_bytes!(old_b[*o], new_b[k], "cell {} (was {})", k, o);
        }
    }
    // what is outside the cells is the same
    let (oa, na) = (
        nb.root.get("cells").unwrap(),
        new.root.get("cells").unwrap(),
    );
    same_bytes!(&c.bytes[..oa.start], &new.bytes[..na.start]);
    same_bytes!(&c.bytes[oa.end..], &new.bytes[na.end..]);
    if c.style.ids {
        let ids: Vec<&str> = (0..new.len()).filter_map(|k| new.cell_id(k)).collect();
        prop_assert_eq!(ids.len(), new.len());
        let mut sorted = ids.clone();
        sorted.sort();
        sorted.dedup();
        prop_assert_eq!(sorted.len(), ids.len());
    }
    Ok(())
}

/// Seeds the property failed on: the first cell
/// removed before a raw cell that is a YAML block with `tags`: the text
/// put that cell into the header, which cannot carry its metadata, and
/// the save wrote it without its `tags`.
// (a list that grows with each hunt's finding)
#[allow(clippy::single_element_loop)]
#[test]
fn the_moved_hunts_counterexamples_hold() {
    for (seed, what) in [(4535338463940166068, 1)] {
        if let Err(TestCaseError::Fail(e)) = moved_holds(seed, what) {
            panic!("seed {seed}, what {what}: {e}");
        }
    }
}

/// A raw cell that is a YAML block
/// (`---`, `a: 1`, `---`) with `tags`, after a Markdown cell. The text of
/// the notebook without the Markdown cell (removed), or with the raw cell
/// moved first, put it into the header, which has no place for a cell's
/// metadata, and the save wrote it without its `tags`. Now such a cell is
/// written as a raw cell with its tags on its marker, first or not, and
/// keeps them; one without metadata still goes into the header.
#[test]
fn a_raw_front_matter_with_metadata_keeps_it() {
    let st = FileStyle {
        unit: Some(" "),
        nl: "\n",
        final_nl: true,
        shuffle: false,
        ascii: false,
        source_string: false,
        unknown_keys: false,
        ids: true,
    };
    let cell = |kind, source: &str, metadata: Map| Cell {
        kind,
        source: source.into(),
        metadata,
    };
    let tags = vec![("tags".to_string(), Val::List(vec![s("a")]))];
    let cells = vec![
        cell(CellType::Markdown, "intro", vec![]),
        cell(CellType::Raw, "---\na: 1\n---", tags.clone()),
        cell(CellType::Code, "x = 1", vec![]),
    ];
    let nb = Notebook::read(file_of(&mut Rng(1), &cells, Some("python"), &st)).unwrap();
    let removed = cells[1..].to_vec();
    let moved = vec![cells[1].clone(), cells[0].clone(), cells[2].clone()];
    for (what, want) in [("removed", removed), ("moved", moved)] {
        let text = text_for(&nb, &want);
        assert!(
            text.contains("<!-- #raw tags=[\"a\"] -->\n---\na: 1\n---"),
            "{what}: {text}"
        );
        let saved = nb.with_text(&text).unwrap();
        let got: Vec<Cell> = logical(&saved.notebook);
        assert_eq!(got, want, "{what}");
    }
    // first from the start: the text shows its tags, and an edit keeps them
    let nb = Notebook::read(file_of(&mut Rng(1), &cells[1..], Some("python"), &st)).unwrap();
    assert!(!nb.written.first_cell_in_header);
    let saved = nb.with_text(&nb.text().replace("a: 1", "a: 2")).unwrap();
    assert_eq!(saved.notebook.cells[0].cell.metadata, tags);
    assert_eq!(saved.notebook.cell(0).unwrap().1, "---\na: 2\n---");
    // without metadata: in the header, as Jupytext writes it
    let bare = vec![
        cell(CellType::Raw, "---\na: 1\n---", vec![]),
        cell(CellType::Code, "x = 1", vec![]),
    ];
    let nb = Notebook::read(file_of(&mut Rng(1), &bare, Some("python"), &st)).unwrap();
    assert!(nb.written.first_cell_in_header);
    assert!(nb.text().starts_with("---\na: 1\njupyter:"));
}

/// The property `hostile_cells_far_from_an_edit_are_kept` for one seed
/// (rejected when the seed gives no case to try).
fn hostile_far_holds(seed: u64) -> Result<(), TestCaseError> {
    let c = random_case(seed, false);
    prop_assume!(c.cells.len() >= 2);
    let nb = Notebook::read(c.bytes.clone()).unwrap();
    prop_assume!(!faithful(&nb.metadata, &logical(&nb)));
    let mut r = Rng(seed.rotate_left(7) | 1);
    let i = r.below(c.cells.len());
    let own =
        |k: usize| {
            nb.base.own.get(k).cloned().flatten().is_some_and(|o| {
                o.source == nb.cells[k].cell.source && o.kind == nb.cells[k].cell.kind
            })
        };
    prop_assume!(own(i) && (i == 0 || own(i - 1)) && (i + 1 >= nb.len() || own(i + 1)));
    prop_assume!(!(i == 0 && nb.written.first_cell_in_header));
    // the edited cell's text, changed in place (the rest of the text
    // as it was)
    let range = nb
        .written
        .chunks
        .iter()
        .find(|(k, _)| *k == i)
        .unwrap()
        .1
        .clone();
    let lines = py::splitlines(nb.text());
    let mut edited: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
    let kind = nb.cells[i].cell.kind;
    let new_src = clean_source(&mut r);
    let replacement: Vec<String> = match kind {
        CellType::Code => {
            let first = lines[range.start].to_string();
            let last = lines[range.end - 1].to_string();
            let mut v = vec![first];
            v.extend(new_src.lines().map(str::to_string));
            v.push(last);
            v
        }
        CellType::Raw => {
            let mut v = vec!["<!-- #raw -->".to_string()];
            v.extend(new_src.lines().map(str::to_string));
            v.push("<!-- #endraw -->".into());
            v
        }
        CellType::Markdown => {
            let mut v = vec!["<!-- #region -->".to_string()];
            v.extend(new_src.lines().map(str::to_string));
            v.push("<!-- #endregion -->".into());
            v
        }
    };
    edited.splice(range.clone(), replacement);
    let mut text = edited.join("\n");
    text.push('\n');
    let saved = nb.with_text(&text).unwrap();
    let new = &saved.notebook;
    let old_b = cell_bytes(&nb);
    let new_b = cell_bytes(new);
    // every cell not next to the edit is in the new file, in order
    let mut at = 0;
    for (k, b) in old_b.iter().enumerate() {
        if k + 1 >= i && k <= i + 1 {
            continue;
        }
        let found = new_b[at..].iter().position(|x| x == b);
        prop_assert!(found.is_some(), "cell {} lost", k);
        at += found.unwrap() + 1;
    }
    Ok(())
}

/// Seeds the property failed on: two Markdown cells
/// `> quote` and the second edited, where Jupytext's matching gives the
/// first's text to the second cell and rule 11 (as first built) refused,
/// saying a fence was left open where none was.
// (a list that grows with each hunt's finding)
#[allow(clippy::single_element_loop)]
#[test]
fn the_hostile_hunts_counterexamples_hold() {
    for seed in [18218763159767937038] {
        if let Err(TestCaseError::Fail(e)) = hostile_far_holds(seed) {
            panic!("seed {seed}: {e}");
        }
    }
}

/// The property below for one seed: `Ok(false)` when the seed gives no
/// edit to try.
fn one_cell_edit_holds(seed: u64) -> Result<bool, TestCaseError> {
    let (_, bytes) = confusing_case(seed);
    let nb = Notebook::read(bytes).unwrap();
    let edit = one_cell_edit(seed, &nb);
    let Some((i, text)) = edit else {
        return Ok(false);
    };
    // whether the reading sees the edited cell and its neighbours as
    // themselves
    let chunk = nb.written.chunks.iter().position(|(k, _)| *k == i).unwrap();
    let alike = |c: usize| {
        let b = nb
            .base
            .blocks
            .iter()
            .position(|(_, cs)| cs.contains(&c))
            .unwrap();
        nb.read_alike(b)
    };
    // (an edit that leaves its cell open, so that it runs on into the next
    // one, reaches the cell after that too)
    let open = nb.written.chunks.get(chunk + 1).is_some_and(|(_, next)| {
        let lines = |t: &str| -> Vec<String> {
            py::splitlines(t).into_iter().map(str::to_string).collect()
        };
        let new = lines(&text);
        let end = next.end + new.len() - lines(nb.text()).len();
        reads_as(
            &nb.metadata,
            &new[nb.written.chunks[chunk].1.start..end],
            false,
        )
        .len()
            != 3
    });
    let near =
        chunk.saturating_sub(1)..(chunk + 2 + usize::from(open)).min(nb.written.chunks.len());
    match nb.with_text(&text) {
        Ok(saved) => {
            prop_assert!(
                follows_cells(&nb, &saved, &[i]),
                "a cell lost or changed\n{}",
                text
            );
            if nb.cells[i].cell.kind == CellType::Code {
                prop_assert!(
                    saved.from.contains(&Some(i)),
                    "the edited cell's outputs lost\n{}",
                    text
                );
            }
        }
        Err(NotebookError::Misread { .. }) => {
            prop_assert!(
                !near.clone().all(alike),
                "refused, far from a misread run\n{}",
                text
            );
        }
        // A cell that would not read back as written (a first line
        // `%%`, `---`, a marker, typed where the text form cannot carry
        // it): refused rather than written otherwise; rare (2 seeds in
        // 400,000 cases while it was built), never far from a confusing
        // line
        Err(NotebookError::ReadsBack { .. }) => {}
        // The edit leaves a fence open that runs on into a cell it
        // did not touch (the opening line of a Markdown cell's fence
        // removed, a later fence then opening one): refused, never another
        // cell than the edited one
        Err(NotebookError::Joined { cell, .. }) => {
            prop_assert!(cell != i, "the edited cell refused as joined\n{}", text);
        }
        // The edit makes another cell's lines read as part of a cell
        // it did not touch (an indented line after blank lines continuing
        // a Markdown cell): refused, never naming the edited cell
        Err(NotebookError::Rewritten { cell, .. }) => {
            prop_assert!(cell != i, "the edited cell refused as rewritten\n{}", text);
        }
        Err(e) => prop_assert!(false, "{}", e),
    }
    Ok(true)
}

/// The seeds the property failed on while the guard and the test were
/// built: gaps of the guard's earlier forms (a line typed into a run's cell
/// that the reading put into its neighbour, a fence opened inside a run
/// that took cells read as themselves, a run's cell replaced rather than
/// removed, a cell the reading rewrote whose lines were not touched), and
/// edits the test now leaves out (twins, in the file or in the edited
/// text's reading; a cell emptied; an edit that brings its own confusion,
/// even one that keeps the count of cells but joins a neighbour or changes
/// a kind); and a cell dropped by an edit that did not touch it, in
/// a notebook with no misread run.
#[test]
fn the_hunts_counterexamples_hold() {
    for seed in [
        8226090622456161983,
        3050909003584658526,
        10401501041447574427,
        694925129030199560,
        14247845685013953868,
        12089549730648192442,
        1388573030090042205,
        1799735550264089985,
        11229446617703002452,
        10458523955997490240,
        14408632287386117942,
        14120689121268430246,
        13301817334492015831,
        4094863743429526132,
        8705900911395203145,
        15302535651905431090,
        2006652474645446403,
        2218314095250086946,
        // A Markdown cell's first line removed, so that it begins,
        // after blank lines, with an indented line, which the reading
        // takes for code continuing the cell before (that cell rewritten
        // with it before; refused now)
        2021038308400812800,
        // The opening line of a Markdown cell's fence removed, its
        // closing line then opens one that runs to the end of the text,
        // into the next cell (dropped by the save before; refused now)
        5923026724744415115,
        // The closing line of a Markdown cell's fence replaced: it runs on
        // into the next cell, which a misread run follows (refused rightly,
        // two cells from the run)
        16840361756499093196,
    ] {
        if let Err(e) = one_cell_edit_holds(seed) {
            panic!("seed {seed}: {e}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(400), max_global_rejects: cases(400).saturating_mul(250).max(100_000), ..ProptestConfig::default() })]

    /// In a notebook with confusing lines in any
    /// cell, an edit to one cell's text (one that brings no confusion of
    /// its own) either saves with every other cell, and every output,
    /// intact (blank lines and spaces at a source's ends aside: the reading
    /// gives a cell the blank lines after it as its neighbours' markers
    /// say), the edited cell keeping its own; or is refused, and only
    /// when that cell or a neighbour is one the reading does not see as
    /// itself (an edit next to a misread run may join it: a Markdown cell
    /// before a stray marker). Never a silent loss.
    #[test]
    fn an_edit_to_one_cell_saves_or_is_refused(seed in any::<u64>()) {
        prop_assume!(one_cell_edit_holds(seed)?);
    }

}

// ------------------------------------------------- a cell reads back

/// The text with `what` typed at the end of a line that is `line` exactly
/// (its last such line when `last`, else its first), and the cells' sources
/// as that edit means them; `None` when no cell holds that line.
fn typed_at(nb: &Notebook, line: &str, what: &str, last: bool) -> Option<(String, Vec<String>)> {
    let text = nb.text();
    let spans = line_spans(text);
    let mut hits = spans.iter().filter(|&&(a, b)| &text[a..b] == line);
    let &(_, end) = if last {
        hits.next_back()?
    } else {
        hits.next()?
    };
    let mut edited = text.to_string();
    edited.insert_str(end, what);
    // the cell: the one whose source holds the line, the same way round
    let mut sources: Vec<String> = (0..nb.len())
        .map(|i| nb.cell(i).unwrap().1.to_string())
        .collect();
    let order: Vec<usize> = if last {
        (0..sources.len()).rev().collect()
    } else {
        (0..sources.len()).collect()
    };
    let k = order
        .into_iter()
        .find(|&k| sources[k].lines().any(|l| l == line))?;
    let mut lines: Vec<String> = sources[k].split('\n').map(str::to_string).collect();
    let at = if last {
        lines.iter().rposition(|l| l == line)
    } else {
        lines.iter().position(|l| l == line)
    }?;
    lines[at].push_str(what);
    sources[k] = lines.join("\n");
    Some((edited, sources))
}

fn kept_notebook(name: &str) -> Vec<u8> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/notebook/misread")
        .join(name);
    std::fs::read(p).unwrap()
}

/// A written cell reads back as written (rule 10; its proof's six
/// notebooks and its fuzzer's two kept cases): three saves of a character
/// typed at the end of a line, the file opened again between them, write
/// that character and nothing else, and the file shows the text that was
/// sent. Before: the last cell, ending in an open `'''`, got its closing
/// fence written into it at each save (three backticks, then four, then
/// five); a Markdown cell lost its leading `<!-- #md -->` line. A cell
/// that leaves its string open before another cell is still refused.
#[test]
fn misread_notebooks_save_as_typed() {
    let cases: &[(&str, &str, bool)] = &[
        ("unclosed.ipynb", "x = 1", false),
        ("fence-unclosed.ipynb", "x = 1", false),
        ("fence-in-string.ipynb", "x = 1", false),
        ("other-cell.ipynb", "y = 2", false),
        ("quote.ipynb", "print(q)", false),
        ("nb138.ipynb", "plain one", true),
        ("nb523.ipynb", "plain two", false),
    ];
    for &(name, line, last) in cases {
        let mut bytes = kept_notebook(name);
        for n in 1..=3 {
            let nb = Notebook::read(bytes.clone()).unwrap();
            // (the line ends in the `!` of the saves before)
            let line_now = format!("{line}{}", "!".repeat(n - 1));
            let (edited, want) = typed_at(&nb, &line_now, "!", last)
                .unwrap_or_else(|| panic!("{name}, save {n}: no line {line_now:?}"));
            let saved = nb
                .with_text(&edited)
                .unwrap_or_else(|e| panic!("{name}, save {n}: {e}"));
            let back = Notebook::read(saved.notebook.bytes().to_vec()).unwrap();
            let got: Vec<String> = (0..back.len())
                .map(|i| back.cell(i).unwrap().1.to_string())
                .collect();
            assert_eq!(got, want, "{name}, save {n}: the cells");
            assert_eq!(
                back.text(),
                edited,
                "{name}, save {n}: the text shown again"
            );
            bytes = saved.notebook.bytes().to_vec();
        }
    }
    // the cell that leaves its string open before another: refused
    let nb = Notebook::read(kept_notebook("not-last.ipynb")).unwrap();
    let (edited, _) = typed_at(&nb, "x = 1", "!", false).unwrap();
    assert!(matches!(
        nb.with_text(&edited),
        Err(NotebookError::Misread { first: 1, .. })
    ));
}

/// Lines a cell may end in (or hold) that the text form has to carry: open
/// and closed strings, fences of backticks and tildes, blank lines,
/// Jupytext's markers, magics.
const ENDINGS: &[&str] = &[
    "'''",
    "\"\"\"",
    "x = '''",
    "s = \"\"\"",
    "q = \"'''\"",
    "```",
    "````",
    "`````",
    "```python",
    "~~~",
    "~~~~",
    "",
    "",
    "   ",
    "<!-- #md -->",
    "<!-- #region -->",
    "<!-- #endregion -->",
    "<!-- #raw -->",
    "<!-- #endraw -->",
    "<!--",
    "-->",
    "%time x  # escape",
    "%%bash",
    "# %%",
    "\\",
];

/// A notebook of a few cells, each of plain lines and lines of `ENDINGS`
/// (often last), each with a plain line to type into; the plain lines.
fn endings_case(seed: u64) -> (Vec<u8>, Vec<String>) {
    let mut r = Rng(seed | 1);
    let mut plain = Vec::new();
    let cells: Vec<Cell> = (0..1 + r.below(5))
        .map(|i| {
            let kind = *r.pick(&[
                CellType::Code,
                CellType::Code,
                CellType::Markdown,
                CellType::Raw,
            ]);
            let mut lines: Vec<String> = (0..r.below(3))
                .map(|_| r.pick(ENDINGS).to_string())
                .collect();
            let p = format!("plain {i}");
            lines.insert(r.below(lines.len() + 1), p.clone());
            plain.push(p);
            for _ in 0..1 + r.below(2) {
                lines.push(r.pick(ENDINGS).to_string());
            }
            Cell {
                kind,
                source: lines.join("\n"),
                metadata: vec![],
            }
        })
        .collect();
    let st = random_style(&mut r);
    let kernel = if r.chance(0.8) { Some("python") } else { None };
    (file_of(&mut r, &cells, kernel, &st), plain)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(400), ..ProptestConfig::default() })]

    /// Cells that end in quotes, backticks, tildes,
    /// blank lines and markers: a character typed at the end of one of
    /// their lines either saves as typed (that cell's source has it, no
    /// other source changes, and the file shows the very text that was
    /// sent: nothing grows from one save to the next), or is refused,
    /// and then only because the reading runs that cell into its
    /// neighbours (a string or region left open before another
    /// cell). Never a save the text does not show.
    #[test]
    fn a_typed_character_saves_as_typed(seed in any::<u64>()) {
        let (bytes, plain) = endings_case(seed);
        let nb = Notebook::read(bytes).unwrap();
        let mut r = Rng(seed.rotate_left(7) | 1);
        let line = r.pick(&plain).clone();
        let Some((edited, want)) = typed_at(&nb, &line, "Z", false) else {
            // the plain line is not a line of the text (a lone `\r` style)
            return Ok(());
        };
        match nb.with_text(&edited) {
            Ok(saved) => {
                let back = Notebook::read(saved.notebook.bytes().to_vec()).unwrap();
                let got: Vec<String> =
                    (0..back.len()).map(|i| back.cell(i).unwrap().1.to_string()).collect();
                if (0..nb.base.blocks.len()).all(|b| nb.read_alike(b)) {
                    prop_assert_eq!(&got, &want, "the cells, for {:?}", edited);
                    prop_assert_eq!(back.text(), edited.as_str());
                } else {
                    // a notebook whose text the reading cannot show cell by
                    // cell (a cell holding its own `<!-- #endregion -->`):
                    // no line lost or changed but the one typed in, though
                    // blank lines at a source's ends may move and such a
                    // cell may be split where its marker is (DESIGN.md,
                    // Known limits)
                    let lines = |v: &[String]| -> Vec<String> {
                        v.iter()
                            .flat_map(|x| x.split('\n'))
                            .filter(|l| !py::is_blank(l))
                            .map(str::to_string)
                            .collect()
                    };
                    prop_assert_eq!(lines(&got), lines(&want), "the lines, for {:?}", edited);
                }
            }
            Err(NotebookError::Misread { .. }) => {
                prop_assert!((0..nb.base.blocks.len()).any(|b| !nb.read_alike(b)));
            }
            Err(e) => return Err(TestCaseError::fail(format!("{e}\n{edited}"))),
        }
    }
}
