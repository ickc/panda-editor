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
        let mut sources: Vec<String> = cells.iter().chain(c.cells.iter()).map(|c| black_invariant(&c.source)).collect();
        sources.sort();
        sources.dedup();
        prop_assume!(sources.len() == distinct_count(&c.cells, &cells));
        let saved = nb.with_text(&text_for(&nb, &cells)).unwrap();
        let new = &saved.notebook;
        let got: Vec<(CellType, &str)> = new.cells.iter().map(|c| (c.cell.kind, c.cell.source.as_str())).collect();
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
        let (oa, na) = (nb.root.get("cells").unwrap(), new.root.get("cells").unwrap());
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
    }

    /// In a notebook Jupytext cannot read back (hostile cells), an edit
    /// to a cell far from them leaves them as they were.
    #[test]
    fn hostile_cells_far_from_an_edit_are_kept(seed in any::<u64>()) {
        let c = random_case(seed, false);
        prop_assume!(c.cells.len() >= 2);
        let nb = Notebook::read(c.bytes.clone()).unwrap();
        prop_assume!(!faithful(&nb.metadata, &logical(&nb)));
        let mut r = Rng(seed.rotate_left(7) | 1);
        let i = r.below(c.cells.len());
        let own = |k: usize| nb.base.own.get(k).cloned().flatten().is_some_and(|o| o.source == nb.cells[k].cell.source && o.kind == nb.cells[k].cell.kind);
        prop_assume!(own(i) && (i == 0 || own(i - 1)) && (i + 1 >= nb.len() || own(i + 1)));
        prop_assume!(!(i == 0 && nb.written.first_cell_in_header));
        // the edited cell's text, changed in place (the rest of the text
        // as it was)
        let range = nb.written.chunks.iter().find(|(k, _)| *k == i).unwrap().1.clone();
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
        let saved = nb.with_text(&text).unwrap();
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
                            let new = nb.with_text(&text).unwrap().notebook;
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
