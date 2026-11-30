//! A notebook's outputs as Panda shows them (DESIGN, "Notebooks in the
//! editor"): never run. The page gets, for each output, its text (cut to
//! what the editor shows under a cell) and what an image's address needs;
//! the preview gets HTML made here, every string of an output escaped but
//! an HTML output's, which goes into an attribute for the page to put in a
//! shadow root of the preview's frame (a frame that runs no script).
//!
//! Made once for each notebook file (the outputs do not change with
//! typing): [`Shown::of`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::notebook::{FIGURE, Notebook, Output, OutputKind, Outputs, ReprKind};
use crate::protocol::{CellShown, ShownItem, ShownOutput};
use crate::render::{self, Extensions};

/// The most of a text output the page gets for the editor, in lines and
/// in bytes: the rest is the preview's.
pub const EDITOR_LINES: usize = 30;
pub const EDITOR_BYTES: usize = 8 << 10;

/// The most text of outputs one `outputs` event carries (the page's
/// connection holds 40 MB at most): beyond, an output's text is left to
/// the preview.
pub const PAGE_BUDGET: usize = 4 << 20;

/// The most of outputs' HTML and text one rendering of a notebook holds:
/// beyond, an output is named, not shown.
pub const PREVIEW_BUDGET: usize = 8 << 20;

/// The types an output is served as (and only those: the address can only
/// ever give an image, or a plotly figure's JSON for the page to draw).
pub const OUTPUT_TYPES: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
    ("plotly", FIGURE),
];

/// An output's type by its name in an address (`png`), or `None`.
pub fn output_type(name: &str) -> Option<&'static str> {
    OUTPUT_TYPES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, m)| *m)
}

fn image_name(mime: &str) -> Option<&'static str> {
    OUTPUT_TYPES
        .iter()
        .find(|(_, m)| *m == mime)
        .map(|(n, _)| *n)
}

/// One code cell's outputs, as shown.
#[derive(Clone, Debug)]
struct Cell {
    count: Option<i64>,
    outputs: Vec<(Output, ShownOutput)>,
}

/// What the preview shows of a cell's outputs beyond [`PREVIEW_BUDGET`].
pub const NOT_SHOWN: &str = "<div class=\"nb-outputs\">\n<p class=\"nb-unshown\">Not shown: this notebook's outputs are more than the preview shows at once (8 MB).</p>\n</div>\n";

/// A cell's outputs' HTML, made (`None`: it has none).
type Made = Option<Arc<str>>;

/// A notebook's outputs, as shown: made from the file once.
#[derive(Debug, Default)]
pub struct Shown {
    /// By the notebook's cell; `None` for a cell that is not code.
    cells: Vec<Option<Cell>>,
    /// The preview's HTML of each cell's outputs made so far, for a path.
    html: std::sync::Mutex<HashMap<(usize, String), Made>>,
}

impl Shown {
    pub fn of(nb: &Notebook) -> Shown {
        let cells = (0..nb.len())
            .map(|n| {
                nb.outputs(n).map(
                    |Outputs {
                         execution_count,
                         outputs,
                     }| Cell {
                        count: execution_count,
                        outputs: outputs
                            .into_iter()
                            .enumerate()
                            .map(|(i, o)| {
                                let page = for_page(&o, i);
                                (o, page)
                            })
                            .collect(),
                    },
                )
            })
            .collect();
        Shown {
            cells,
            html: Default::default(),
        }
    }

    /// What `styled`'s `cells` says of the notebook's cell `n`: `None`
    /// when nothing is shown under it (no count, no output).
    pub fn cell(&self, n: usize) -> Option<CellShown> {
        let c = self.cells.get(n)?.as_ref()?;
        if c.count.is_none() && c.outputs.is_empty() {
            return None;
        }
        Some(CellShown {
            n,
            count: c.count,
            outputs: c.outputs.iter().map(|(o, _)| o.hash.clone()).collect(),
            run: None,
        })
    }

    /// The page's outputs whose hashes `wanted` gives (each once, in
    /// order), within [`PAGE_BUDGET`] of text.
    pub fn for_page<'a>(&self, wanted: impl Iterator<Item = &'a str>) -> Vec<ShownOutput> {
        let mut by_hash = HashMap::new();
        for c in self.cells.iter().flatten() {
            for (o, page) in &c.outputs {
                by_hash.entry(o.hash.as_str()).or_insert(page);
            }
        }
        let mut seen = HashSet::new();
        let mut budget = PAGE_BUDGET;
        let mut out = Vec::new();
        for h in wanted {
            let Some(page) = by_hash.get(h) else { continue };
            if !seen.insert(h) {
                continue;
            }
            let mut page = (*page).clone();
            for item in &mut page.items {
                if let Some(t) = &item.text {
                    if t.len() > budget {
                        item.text = Some(String::new());
                        item.more = true;
                    } else {
                        budget -= t.len();
                    }
                }
            }
            out.push(page);
        }
        out
    }

    /// The preview's HTML of the notebook's cell `n`'s outputs, for the
    /// notebook at `path`; `None` when it has none. Made once for each
    /// cell and path (a rendering asks at every change of the text).
    pub fn preview(&self, n: usize, path: &str, extensions: Extensions) -> Option<Arc<str>> {
        let key = (n, path.to_string());
        let mut made = self.html.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(html) = made.get(&key) {
            return html.clone();
        }
        let html = self.make_preview(n, path, extensions).map(Arc::from);
        made.insert(key, html.clone());
        html
    }

    fn make_preview(&self, n: usize, path: &str, extensions: Extensions) -> Option<String> {
        let c = self.cells.get(n)?.as_ref()?;
        if c.outputs.is_empty() {
            return None;
        }
        let mut html = String::from("<div class=\"nb-outputs\">\n");
        if let Some(count) = c.count {
            html.push_str(&format!("<div class=\"nb-count\">[{count}]</div>\n"));
        }
        for (i, (o, _)) in c.outputs.iter().enumerate() {
            html.push_str(&output_html(
                o,
                &|mime| image_address(path, n, i, mime, &o.hash),
                extensions,
            ));
        }
        // (a cell whose outputs bring their own scripts: its place to open
        // them live, which the page fills as the library's trust says;
        // DESIGN, "Live outputs")
        if let Some((o, _)) = c.outputs.iter().find(|(o, _)| o.scripts) {
            html.push_str(&format!(
                "<div class=\"nb-live\" data-panda-live=\"{n}\" data-panda-hash=\"{}\"></div>\n",
                escape(&o.hash)
            ));
        }
        html.push_str("</div>\n");
        Some(html)
    }
}

/// The address of an output's image, relative to the preview's base for
/// the notebook at `path` (`library/` and its folder): the server's
/// `output/` route, which serves it only when the cell, the output and
/// the hash agree (DESIGN, protocol 0).
pub fn image_address(path: &str, cell: usize, output: usize, mime: &str, hash: &str) -> String {
    let up = "../".repeat(path.split('/').count());
    let ty = image_name(mime).unwrap_or("png");
    format!(
        "{up}output/{}?cell={cell}&output={output}&type={ty}&hash={hash}",
        encode_path(path)
    )
}

/// Each part of a path percent-encoded (all but letters, digits and
/// `-._~`), the parts joined by `/`.
fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for (i, part) in path.split('/').enumerate() {
        if i > 0 {
            out.push('/');
        }
        for b in part.bytes() {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

/// Text made safe for HTML, in an element or an attribute.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// A text cut for the editor: at most [`EDITOR_LINES`] lines and
/// [`EDITOR_BYTES`] bytes (at a character); whether it was cut.
fn editor_cut(text: &str) -> (String, bool) {
    let mut end = text.len().min(EDITOR_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    if let Some((i, _)) = text[..end].match_indices('\n').nth(EDITOR_LINES - 1) {
        end = i;
    }
    let cut = text[..end].trim_end_matches('\n');
    (cut.to_string(), end < text.trim_end_matches('\n').len())
}

fn for_page(o: &Output, index: usize) -> ShownOutput {
    let (kind, name, ename, evalue) = match &o.kind {
        OutputKind::Stream { name } => ("stream", Some(name.clone()), None, None),
        OutputKind::Error { ename, evalue } => {
            ("error", None, Some(ename.clone()), Some(evalue.clone()))
        }
        OutputKind::ExecuteResult { .. } => ("result", None, None, None),
        OutputKind::DisplayData => ("display", None, None, None),
        OutputKind::Other(t) => ("other", Some(t.clone()), None, None),
    };
    let items = o
        .reprs
        .iter()
        .map(|r| {
            let mut item = ShownItem {
                mime: r.mime.clone(),
                how: String::new(),
                text: None,
                more: false,
                size: None,
                width: None,
                height: None,
            };
            match &r.kind {
                ReprKind::Text { text, full } => {
                    let (t, cut) = editor_cut(text);
                    item.how = "text".into();
                    item.more = cut || *full > text.len();
                    item.text = Some(t);
                }
                ReprKind::Image { bytes } => {
                    item.how = "image".into();
                    item.size = Some(*bytes);
                }
                ReprKind::Figure {
                    bytes,
                    width,
                    height,
                } => {
                    item.how = "figure".into();
                    item.size = Some(*bytes);
                    item.width = Some(*width);
                    item.height = Some(*height);
                }
                ReprKind::Html { .. } => item.how = "html".into(),
                ReprKind::TooLarge { bytes } => {
                    item.how = "large".into();
                    item.size = Some(*bytes);
                }
                ReprKind::Unshown => item.how = "none".into(),
            }
            item
        })
        .collect();
    ShownOutput {
        hash: o.hash.clone(),
        kind: kind.into(),
        name,
        ename,
        evalue,
        index,
        items,
        scripts: o.scripts,
    }
}

/// How large, in words (`3.2 MB`, `14 KB`).
fn size(bytes: usize) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / f64::from(1 << 20))
    } else {
        format!("{} KB", bytes.div_ceil(1 << 10))
    }
}

/// What says that a text was cut, for the preview.
fn cut_note(shown: usize, full: usize) -> String {
    if full > shown {
        format!(
            "<p class=\"nb-cut\">Cut: {} of {} shown.</p>\n",
            size(shown),
            size(full)
        )
    } else {
        String::new()
    }
}

/// The TeX of a `text/latex` output, for the typesetter: its `$$` or `$`
/// taken off, in a display formula (an environment as it is).
fn latex(text: &str) -> String {
    let t = text.trim();
    let inner = t
        .strip_prefix("$$")
        .and_then(|x| x.strip_suffix("$$"))
        .or_else(|| t.strip_prefix('$').and_then(|x| x.strip_suffix('$')))
        .or_else(|| t.strip_prefix("\\[").and_then(|x| x.strip_suffix("\\]")))
        .unwrap_or(t)
        .trim();
    let tex = if inner.starts_with("\\begin") {
        inner.to_string()
    } else {
        format!("\\[{inner}\\]")
    };
    format!("<span class=\"math display\">{}</span>", escape(&tex))
}

/// An output's HTML for the preview: its richest representation the
/// preview shows (an image, HTML, Markdown, LaTeX, then plain text), as
/// Jupyter chooses.
fn output_html(o: &Output, address: &dyn Fn(&str) -> String, extensions: Extensions) -> String {
    let pre = |class: &str, text: &str, full: usize| {
        format!(
            "<pre class=\"{class}\">{}</pre>\n{}",
            escape(text),
            cut_note(text.len(), full)
        )
    };
    match &o.kind {
        OutputKind::Stream { name } => {
            let class = if name == "stderr" {
                "nb-stream nb-stderr"
            } else {
                "nb-stream"
            };
            match o.reprs.first().map(|r| &r.kind) {
                Some(ReprKind::Text { text, full }) => pre(class, text, *full),
                _ => String::new(),
            }
        }
        OutputKind::Error { ename, evalue } => match o.reprs.first().map(|r| &r.kind) {
            Some(ReprKind::Text { text, full }) if !text.is_empty() => pre("nb-error", text, *full),
            _ => pre("nb-error", &format!("{ename}: {evalue}"), 0),
        },
        OutputKind::Other(t) => format!(
            "<p class=\"nb-unshown\">An output of the type {}: not shown.</p>\n",
            escape(t)
        ),
        OutputKind::ExecuteResult { .. } | OutputKind::DisplayData => {
            // the richest representation shown, in Jupyter's order; a
            // plotly figure before its HTML (which runs scripts the preview
            // does not), after a picture already made (nothing to draw)
            let rank = |mime: &str, k: &ReprKind| match k {
                ReprKind::Image { .. } => Some(0),
                ReprKind::Figure { .. } => Some(1),
                ReprKind::Html { .. } => Some(2),
                ReprKind::Text { .. } if mime == "text/markdown" => Some(3),
                ReprKind::Text { .. } if mime == "text/latex" => Some(4),
                ReprKind::Text { .. } if mime == "text/plain" => Some(5),
                ReprKind::TooLarge { .. } => Some(6),
                _ => None,
            };
            let best = o
                .reprs
                .iter()
                .filter_map(|r| rank(&r.mime, &r.kind).map(|n| (n, r)))
                .min_by_key(|(n, _)| *n)
                .map(|(_, r)| r);
            match best.map(|r| (r.mime.as_str(), &r.kind)) {
                Some((mime, ReprKind::Image { .. })) => format!(
                    "<p class=\"nb-image\"><img src=\"{}\" alt=\"\" /></p>\n",
                    escape(&address(mime))
                ),
                // (drawn by the page, with plotly.js in a sealed frame, as a
                // picture it puts in place of the words; DESIGN, "Plotly
                // figures as pictures")
                // (its place held at its picture's size, as wide as the
                // preview allows: no jump when the picture comes)
                Some((mime, ReprKind::Figure { width, height, .. })) => format!(
                    "<div class=\"nb-figure\" style=\"width: min(100%, {width}px); aspect-ratio: {width} / {height}\" data-panda-figure=\"{}\" data-panda-hash=\"{}\"><p class=\"nb-unshown\">A plotly figure: being drawn.</p></div>\n",
                    escape(&address(mime)),
                    escape(&o.hash)
                ),
                // (parsed by the page on its own, into a shadow root: its
                // markup cannot reach the rest of the preview)
                Some((_, ReprKind::Html { html })) => format!(
                    "<div class=\"nb-html\" data-panda-html=\"{}\"></div>\n",
                    escape(html)
                ),
                // (read with raw HTML off: its markup is text, so that it
                // cannot reach the rest of the preview; its formulas are
                // typeset as a note's)
                Some(("text/markdown", ReprKind::Text { text, full })) => format!(
                    "<div class=\"nb-markdown\">\n{}</div>\n{}",
                    render::render(
                        text,
                        extensions
                            .without(pandadown::Extension::RawHtml)
                            .without(pandadown::Extension::RawAttribute)
                    )
                    .html,
                    cut_note(text.len(), *full)
                ),
                Some(("text/latex", ReprKind::Text { text, .. })) => {
                    format!("<div class=\"nb-latex\">{}</div>\n", latex(text))
                }
                Some((_, ReprKind::Text { text, full })) => pre("nb-plain", text, *full),
                Some((mime, ReprKind::TooLarge { bytes })) => format!(
                    "<p class=\"nb-unshown\">An output of the type {} of {}: too large to show.</p>\n",
                    escape(mime),
                    size(*bytes)
                ),
                // (JavaScript alone: its cell's place to open it live
                // speaks for it)
                _ if o.scripts => String::new(),
                _ => match o.reprs.first() {
                    Some(r) => format!(
                        "<p class=\"nb-unshown\">An output of the type {}: not shown.</p>\n",
                        escape(&r.mime)
                    ),
                    None => String::new(),
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_escapes() {
        assert_eq!(
            image_address("a b/n.ipynb", 3, 1, "image/png", "ab"),
            "../../output/a%20b/n.ipynb?cell=3&output=1&type=png&hash=ab"
        );
        assert_eq!(
            image_address("n.ipynb", 0, 0, "image/svg+xml", "h"),
            "../output/n.ipynb?cell=0&output=0&type=svg&hash=h"
        );
        assert_eq!(
            escape("<a href=\"x\">'&'</a>"),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
        );
        assert_eq!(output_type("svg"), Some("image/svg+xml"));
        assert_eq!(output_type("plotly"), Some(FIGURE));
        assert_eq!(output_type("html"), None);
        assert_eq!(output_type("json"), None);
        assert_eq!(
            image_address("n.ipynb", 2, 0, FIGURE, "h"),
            "../output/n.ipynb?cell=2&output=0&type=plotly&hash=h"
        );
    }

    #[test]
    fn cut_for_the_editor() {
        let long = (0..100)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let (t, cut) = editor_cut(&long);
        assert!(cut);
        assert_eq!(t.lines().count(), EDITOR_LINES);
        assert_eq!(editor_cut("a\nb\n"), ("a\nb".to_string(), false));
        let (t, cut) = editor_cut(&"é".repeat(EDITOR_BYTES));
        assert!(cut && t.len() <= EDITOR_BYTES);
    }

    #[test]
    fn latex_for_the_typesetter() {
        assert_eq!(
            latex("$$x^2$$"),
            "<span class=\"math display\">\\[x^2\\]</span>"
        );
        assert_eq!(
            latex("$a<b$"),
            "<span class=\"math display\">\\[a&lt;b\\]</span>"
        );
        assert_eq!(
            latex("\\begin{align}a\\end{align}"),
            "<span class=\"math display\">\\begin{align}a\\end{align}</span>"
        );
    }
}
