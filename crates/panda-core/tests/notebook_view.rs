//! A notebook as the editor shows it (DESIGN, "Notebooks in the editor"):
//! its text styled and rendered, its Markdown cells as one document with a
//! block structure each, its outputs shown, never run. Every notebook here
//! is made by the test.

use std::borrow::Cow;

use panda_core::notebook::{Notebook, NotebookError};
use panda_core::render::{self, Rendered, default_extensions, render_notebook};
use panda_core::shown::{self, Shown};
use panda_core::style::{self, STYLES};
use serde_json::{Value, json};

/// A notebook of these cells (nbformat 4.5, a Python kernel).
fn notebook(cells: Vec<Value>) -> Vec<u8> {
    let nb = json!({
        "cells": cells,
        "metadata": {
            "kernelspec": {"display_name": "Python 3", "language": "python", "name": "python3"},
            "language_info": {"name": "python"}
        },
        "nbformat": 4,
        "nbformat_minor": 5
    });
    serde_json::to_vec_pretty(&nb).unwrap()
}

fn md(id: &str, source: &str) -> Value {
    json!({"cell_type": "markdown", "id": id, "metadata": {}, "source": source})
}

fn raw(id: &str, source: &str) -> Value {
    json!({"cell_type": "raw", "id": id, "metadata": {}, "source": source})
}

fn code(id: &str, source: &str, count: Option<i64>, outputs: Vec<Value>) -> Value {
    json!({"cell_type": "code", "id": id, "metadata": {}, "source": source,
           "execution_count": count, "outputs": outputs})
}

fn stream(text: &str) -> Value {
    json!({"output_type": "stream", "name": "stdout", "text": text})
}

/// The tokens read back: each span's start and end (UTF-16 units) and its
/// style's name.
fn spans(tokens: &[u32]) -> Vec<(u32, u32, &'static str)> {
    let name = |n: u32| match &STYLES[n as usize - 1].name {
        Cow::Borrowed(name) => *name,
        Cow::Owned(_) => unreachable!(),
    };
    let mut out: Vec<(u32, u32, &'static str)> = Vec::new();
    let mut open = Vec::new();
    let mut at = 0;
    for t in tokens.chunks(2) {
        at += t[0];
        if t[1] == 0 {
            let i: usize = open.pop().expect("an end with nothing open");
            out[i].1 = at;
        } else {
            open.push(out.len());
            out.push((at, at, name(t[1])));
        }
    }
    assert!(open.is_empty(), "a span never ended");
    out
}

/// The spans of `name` in `text`, as the text they cover.
fn covered<'a>(text: &'a str, s: &[(u32, u32, &str)], name: &str) -> Vec<&'a str> {
    // (ASCII texts: units are bytes)
    s.iter()
        .filter(|x| x.2 == name)
        .map(|x| &text[x.0 as usize..x.1 as usize])
        .collect()
}

fn styled(nb: &Notebook, text: &str) -> style::Styling {
    let shown = Shown::of(nb);
    style::notebook(
        text,
        &nb.layout(text),
        &|n| shown.cell(n),
        default_extensions(),
    )
}

#[test]
fn cells_are_styled_each_on_its_own() {
    let bytes = notebook(vec![
        md("a", "# Title\n\nSome *open emphasis"),
        md("b", "and *this* is its own"),
        code(
            "c",
            "x = 'a string'\nprint(x)",
            Some(1),
            vec![stream("a string\n")],
        ),
        raw("d", "raw *text*"),
        code("e", "y = 2", None, vec![]),
    ]);
    let nb = Notebook::read(bytes).unwrap();
    let text = nb.text().to_string();
    let st = styled(&nb, &text);
    let s = spans(&st.tokens);
    // the header is a metadata block
    assert!(covered(&text, &s, "metadata")[0].starts_with("---\njupyter:"));
    // a cell's span covers its text; each kind its own
    assert_eq!(
        covered(&text, &s, "cell-markdown"),
        ["# Title\n\nSome *open emphasis", "and *this* is its own"]
    );
    assert_eq!(covered(&text, &s, "cell-code").len(), 2);
    assert_eq!(
        covered(&text, &s, "cell-raw"),
        ["<!-- #raw -->\nraw *text*\n<!-- #endraw -->"]
    );
    // the emphasis left open in the first cell reaches nothing: the
    // second's is its own, and a raw cell is not read
    assert_eq!(covered(&text, &s, "emphasis"), ["*this*"]);
    // the code cells are fenced blocks in Python
    assert_eq!(st.languages, ["python", "python"]);
    let code_cells = covered(&text, &s, "code-block");
    assert_eq!(
        code_cells,
        [
            "```python\nx = 'a string'\nprint(x)\n```",
            "```python\ny = 2\n```"
        ]
    );
    // what is shown under each code cell: the first has a count and an
    // output, the second nothing (left out at the end)
    assert_eq!(st.cells.len(), 1);
    let c = st.cells[0].as_ref().unwrap();
    assert_eq!((c.n, c.count, c.outputs.len()), (2, Some(1), 1));
}

#[test]
fn an_open_fence_reaches_only_what_jupytext_reads_with_it() {
    let bytes = notebook(vec![
        md("a", "Text"),
        code("b", "1 + 1", Some(1), vec![]),
        md("c", "Middle"),
        code("d", "2 + 2", Some(2), vec![]),
        md("e", "After *it*"),
    ]);
    let nb = Notebook::read(bytes).unwrap();
    // a fence opened in the first cell, not closed
    let text = nb.text().replacen("Text", "Text\n\n```text\nopen", 1);
    let st = styled(&nb, &text);
    let s = spans(&st.tokens);
    // Jupytext reads the open fence to the next closing one, the first
    // code cell's, and the text after it with it; the next code cell and
    // the Markdown cell after it are read each on its own, as alone
    let cells = covered(&text, &s, "cell-markdown");
    assert_eq!(cells.len(), 2);
    assert!(cells[0].starts_with("Text\n\n```text\nopen") && cells[0].ends_with("Middle"));
    assert_eq!(cells[1], "After *it*");
    assert_eq!(covered(&text, &s, "cell-code"), ["```python\n2 + 2\n```"]);
    assert_eq!(covered(&text, &s, "emphasis"), ["*it*"]);
    // and the save reads it so too: it would drop the first code cell and
    // the Markdown cell after it, which the edit did not touch, so it is
    // refused while the fence is open (before, it
    // was written after the server's long pause)
    let e = nb.with_text(&text).unwrap_err();
    assert!(
        matches!(&e, NotebookError::Joined { cell: 1, line } if line == "1 + 1"),
        "{e:?}"
    );
    assert!(e.waits());
    // closed, it is saved, every cell kept
    let closed = text.replacen("open", "open\n```", 1);
    let saved = nb.with_text(&closed).unwrap().notebook;
    assert_eq!(saved.len(), 5);
    assert_eq!(saved.cell(0).unwrap().1, "Text\n\n```text\nopen\n```");
    assert_eq!(saved.cell(saved.len() - 1).unwrap().1, "After *it*");
}

#[test]
fn the_preview_follows_each_cell_and_shows_its_outputs() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let bytes = notebook(vec![
        md("a", "# One\n\nTwo[^1]\n\n[^1]: a note"),
        code(
            "b",
            "print('<b>')",
            Some(3),
            vec![
                stream("<b>not bold</b>\n"),
                json!({"output_type": "error", "ename": "ValueError", "evalue": "no",
                       "traceback": ["\u{1b}[0;31mValueError\u{1b}[0m: no <script>"]}),
                json!({"output_type": "display_data", "metadata": {},
                       "data": {"image/png": png, "text/plain": "<Figure>"}}),
                json!({"output_type": "execute_result", "execution_count": 3, "metadata": {},
                       "data": {"text/html": "<div>\"x\"</div><script>alert(1)</script>",
                                "text/plain": "x"}}),
                json!({"output_type": "display_data", "metadata": {},
                       "data": {"text/latex": "$$x^2$$"}}),
                json!({"output_type": "display_data", "metadata": {},
                       "data": {"text/markdown": "**strong** <div class=\"open\">"}}),
                json!({"output_type": "display_data", "metadata": {},
                       "data": {"application/json": {"a": 1}}}),
            ],
        ),
        raw("c", "<i>raw</i>"),
    ]);
    let nb = Notebook::read(bytes).unwrap();
    let text = nb.text().to_string();
    let layout = nb.layout(&text);
    let shown = Shown::of(&nb);
    let r = render_notebook(
        &text,
        &layout,
        &mut |n| {
            shown
                .preview(n, "d/n b.ipynb", default_extensions())
                .map(|h| h.to_string())
        },
        default_extensions(),
    );
    let html = &r.html;
    // every piece has lines, in the whole text's lines, but the last: the
    // footnotes, at the end, as a note's
    let p = pieces(&r);
    let (notes, p) = p.split_last().unwrap();
    assert_eq!(notes.1, None);
    assert!(
        notes.0.contains("footnotes") && notes.0.contains("a note"),
        "{html}"
    );
    let lines: Vec<(u32, u32)> = p
        .iter()
        .map(|(_, l)| l.expect("a piece without lines"))
        .collect();
    let line_of = |needle: &str| text.lines().position(|l| l.contains(needle)).unwrap() as u32 + 1;
    assert_eq!(lines[0], (line_of("# One"), line_of("# One")));
    let code_line = line_of("print('<b>')");
    assert!(lines.iter().any(|&(a, b)| a < code_line && code_line < b));
    // outputs escaped, the HTML output in an attribute, never as markup
    assert!(
        html.contains("<pre class=\"nb-stream\">&lt;b&gt;not bold&lt;/b&gt;\n</pre>"),
        "{html}"
    );
    assert!(
        html.contains("<pre class=\"nb-error\">ValueError: no &lt;script&gt;</pre>"),
        "{html}"
    );
    assert!(!html.contains("<script>"), "{html}");
    assert!(
        html.contains("data-panda-html=\"&lt;div&gt;&quot;x&quot;&lt;/div&gt;&lt;script&gt;"),
        "{html}"
    );
    assert!(html.contains("<div class=\"nb-count\">[3]</div>"), "{html}");
    let img = format!(
        "src=\"../../output/d/n%20b.ipynb?cell=1&amp;output=2&amp;type=png&amp;hash={}\"",
        nb.outputs(1).unwrap().outputs[2].hash
    );
    assert!(html.contains(&img), "{html}");
    assert!(
        html.contains("<span class=\"math display\">\\[x^2\\]</span>"),
        "{html}"
    );
    assert!(html.contains("<strong>strong</strong>"), "{html}");
    // a Markdown output's raw HTML is text
    assert!(html.contains("&lt;div class="), "{html}");
    assert!(!html.contains("<div class=\"open\">"), "{html}");
    assert!(html.contains("application/json: not shown"), "{html}");
    assert!(
        html.contains("<pre class=\"nb-raw\">&lt;i&gt;raw&lt;/i&gt;</pre>"),
        "{html}"
    );
    // the header is not shown
    assert!(!html.contains("kernelspec"), "{html}");
}

#[test]
fn the_page_gets_text_and_addresses_never_html() {
    let long: String = (0..50).map(|i| format!("{i}\n")).collect();
    let bytes = notebook(vec![code(
        "a",
        "x",
        Some(1),
        vec![
            stream(&long),
            json!({"output_type": "execute_result", "execution_count": 1, "metadata": {},
                   "data": {"text/html": "<b>x</b>"}}),
            stream(&long),
        ],
    )]);
    let nb = Notebook::read(bytes).unwrap();
    let shown = Shown::of(&nb);
    let c = shown.cell(0).unwrap();
    assert_eq!(c.outputs.len(), 3);
    // the same output twice is sent once
    assert_eq!(c.outputs[0], c.outputs[2]);
    let page = shown.for_page(c.outputs.iter().map(String::as_str));
    assert_eq!(page.len(), 2);
    let t = &page[0].items[0];
    assert_eq!((t.how.as_str(), t.more), ("text", true));
    assert_eq!(
        t.text.as_ref().unwrap().lines().count(),
        shown::EDITOR_LINES
    );
    let h = &page[1].items[0];
    assert_eq!((h.how.as_str(), h.text.as_deref()), ("html", None));
}

/// The pieces of a rendering: each one's HTML and its lines (first and
/// last), as the page reads them.
fn pieces(r: &Rendered) -> Vec<(String, Option<(u32, u32)>)> {
    let units: Vec<u16> = r.html.encode_utf16().collect();
    let (mut at, mut last) = (0, 0);
    r.blocks
        .chunks(3)
        .map(|b| {
            let html = String::from_utf16(&units[at..at + b[0] as usize]).unwrap();
            at += b[0] as usize;
            let lines = (b[1] > 0).then(|| {
                let first = last + b[1];
                last = first + b[2];
                (first, last)
            });
            (html, lines)
        })
        .collect()
}

fn rendered(nb: &Notebook, text: &str) -> Rendered {
    render_notebook(text, &nb.layout(text), &mut |_| None, default_extensions())
}

/// A made-up notebook: a footnote and a reference
/// link defined in another cell, an equation numbered in one cell and
/// cited in another; and definitions in a code cell and a raw cell, which
/// define nothing.
fn cross() -> Notebook {
    Notebook::read(notebook(vec![
        md(
            "a",
            "# Cross\n\nA claim.[^far] A [link][ref] defined below. A note in this cell.[^near]\n\n[^near]: Near note.\n\n$$\\begin{equation}\\label{eq:a} a = b \\end{equation}$$",
        ),
        code("b", "[ref]: https://example.org/code\n1 + 1", None, vec![]),
        raw("r", "[ref]: https://example.org/raw\n\n[^far]: Raw note."),
        md(
            "c",
            "Later: see \\eqref{eq:a}.\n\n$$\\begin{equation}\\label{eq:b} c = d \\end{equation}$$\n\n[^far]: Far note, defined in another cell.\n\n[ref]: https://example.org/ref",
        ),
    ]))
    .unwrap()
}

#[test]
fn references_and_notes_resolve_across_cells() {
    let nb = cross();
    let text = nb.text().to_string();
    // the styling: the reference and the far note are a link and a note
    let s = spans(&styled(&nb, &text).tokens);
    assert_eq!(covered(&text, &s, "link"), ["[link][ref]"]);
    assert_eq!(
        covered(&text, &s, "footnote-reference"),
        ["[^far]", "[^near]"]
    );
    // the preview: the link goes where the Markdown cell says (not the
    // code cell, not the raw cell), the notes are numbered across the
    // notebook in the order they are referred to and shown once, at the end
    let r = rendered(&nb, &text);
    let html = &r.html;
    assert!(
        html.contains(r#"<a href="https://example.org/ref">link</a>"#),
        "{html}"
    );
    assert!(
        !html.contains(r#"href="https://example.org/code""#),
        "{html}"
    );
    assert!(
        !html.contains(r#"href="https://example.org/raw""#),
        "{html}"
    );
    let p = pieces(&r);
    let (notes, rest) = p.split_last().unwrap();
    assert_eq!(notes.1, None);
    let far = notes.0.find("Far note, defined in another cell.").unwrap();
    let near = notes.0.find("Near note.").unwrap();
    assert!(far < near, "{}", notes.0);
    assert!(!notes.0.contains("Raw note"), "{}", notes.0);
    assert!(
        rest.iter()
            .all(|(h, l)| l.is_some() && !h.contains("footnotes"))
    );
    assert_eq!(html.matches(r#"class="footnotes"#).count(), 1, "{html}");
    // the equations are each in their own cell's piece (the page numbers
    // them across the preview)
    assert_eq!(html.matches("\\begin{equation}").count(), 2);
}

#[test]
fn a_definition_typed_in_one_cell_changes_the_cell_that_uses_it() {
    let nb = Notebook::read(notebook(vec![
        md("a", "Before, unchanged."),
        md("b", "A [link][ref] and a note.[^n]"),
        code("c", "1 + 1", None, vec![]),
        md("d", "Between, *unchanged*."),
        code("e", "2 + 2", None, vec![]),
        md("f", "The end."),
    ]))
    .unwrap();
    let text = nb.text().to_string();
    let r0 = rendered(&nb, &text);
    assert_eq!(pieces(&r0).len(), 6);
    // a reference's definition typed in the last cell: the second cell's
    // piece changes, and only it is sent
    let typed = text.replacen("The end.", "The end.\n\n[ref]: /there", 1);
    let r1 = rendered(&nb, &typed);
    let p = render::patch(&r0, &r1).unwrap();
    assert_eq!(p.keep, [1, 4]);
    assert_eq!(apply(&r0, &p), (r1.html.clone(), r1.blocks.clone()));
    assert!(
        p.html.contains(r#"<a href="/there">link</a>"#),
        "{}",
        p.html
    );
    // then the note's: the second cell's piece and the end (the
    // footnotes) change; a patch is one run of pieces, so those between
    // are sent too
    let typed = typed.replacen("[ref]: /there", "[ref]: /there\n\n[^n]: The note.", 1);
    let r2 = rendered(&nb, &typed);
    let p = render::patch(&r1, &r2).unwrap();
    assert_eq!(p.keep, [1, 0]);
    assert_eq!(apply(&r1, &p), (r2.html.clone(), r2.blocks.clone()));
    assert_eq!(pieces(&r2).last().unwrap().1, None);
    // typing in the note's text changes only the end
    let r3 = rendered(&nb, &typed.replacen("The note.", "The note, longer.", 1));
    assert_eq!(render::patch(&r2, &r3).unwrap().keep, [6, 0]);
}

/// A page's rendering patched (as `rendering.ts` does).
fn apply(old: &Rendered, p: &render::Patch) -> (String, Vec<u32>) {
    let units: Vec<u16> = old.html.encode_utf16().collect();
    let n = old.blocks.len() / 3;
    let (head, tail) = (p.keep[0] as usize, p.keep[1] as usize);
    let len =
        |from: usize, to: usize| -> usize { (from..to).map(|i| old.blocks[3 * i] as usize).sum() };
    let mut html = String::from_utf16(&units[..len(0, head)]).unwrap();
    html.push_str(&p.html);
    html.push_str(&String::from_utf16(&units[len(0, n - tail)..]).unwrap());
    let mut blocks = old.blocks[..3 * head].to_vec();
    blocks.extend(&p.blocks);
    let at = blocks.len();
    blocks.extend(&old.blocks[3 * (n - tail)..]);
    if tail > 0 {
        blocks[at + 1] = p.gap;
    }
    (html, blocks)
}

/// Markdown cells' sources that refer to nothing in another cell (no
/// reference, no note, no heading's text twice): a fence, an emphasis, a
/// list, a quote, a div, an HTML block left open among them.
const SOURCES: [&str; 14] = [
    "Some *text* and `code`.",
    "*open emphasis",
    "```\nopen fence",
    "- a\n- b",
    "> quote\nlazy",
    "::: warning\ninside",
    "<div>",
    "</div>",
    "{.cls}",
    "Term\n\n: a definition",
    "| a | b |\n|---|---|\n| 1 | 2 |",
    "$$\nx^2\n$$",
    "Term only",
    "[a link](/u) and <https://example.org>",
];

/// A notebook of these cells: `None` a code cell, else a Markdown cell of
/// those sources (a heading of its own when the list is empty).
fn made(cells: &[Option<Vec<usize>>]) -> Notebook {
    let mut heading = 0;
    let cells: Vec<Value> = cells
        .iter()
        .enumerate()
        .map(|(i, c)| match c {
            None => code(&format!("c{i}"), &format!("x = {i}"), None, vec![]),
            Some(parts) if parts.is_empty() => {
                heading += 1;
                md(&format!("m{i}"), &format!("## Heading {heading}"))
            }
            Some(parts) => {
                let s: Vec<&str> = parts.iter().map(|&k| SOURCES[k]).collect();
                md(&format!("m{i}"), &s.join("\n\n"))
            }
        })
        .collect();
    Notebook::read(notebook(cells)).unwrap()
}

fn cells_strategy() -> impl proptest::strategy::Strategy<Value = Vec<Option<Vec<usize>>>> {
    use proptest::prelude::*;
    proptest::collection::vec(
        prop_oneof![
            1 => Just(None),
            3 => proptest::collection::vec(0usize..SOURCES.len(), 0..4).prop_map(Some),
        ],
        1..8,
    )
}

/// A piece's HTML without the line endings around it (where a piece's
/// separating line ending goes depends on what is read with it).
fn trimmed(p: Vec<(String, Option<(u32, u32)>)>) -> Vec<(String, Option<(u32, u32)>)> {
    p.into_iter()
        .map(|(h, l)| (h.trim_matches('\n').to_string(), l))
        .filter(|(h, l)| l.is_some() || !h.is_empty())
        .collect()
}

/// `PROPTEST_CASES` from the environment when set (a long hunt), else
/// 400 (an explicit count in the config would override the environment).
fn cases() -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(400)
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(cases()))]
    /// A notebook whose cells refer to nothing in another is rendered and
    /// styled as each cell read on its own (as before the cells were read
    /// as one document), and the end of the preview has no footnotes.
    #[test]
    fn cells_that_refer_to_nothing_read_as_each_alone(cells in cells_strategy()) {
        let nb = made(&cells);
        let text = nb.text().to_string();
        let layout = nb.layout(&text);
        // each cell alone: a note's rendering and styling of its text
        let mut alone = Vec::new();
        let mut alone_spans = Vec::new();
        for c in &layout.cells {
            let part = &text[c.range.clone()];
            let first = text[..c.range.start].matches('\n').count() as u32;
            if c.kind == panda_core::notebook::CellType::Raw {
                continue;
            }
            let mut p = pieces(&render::render(part, default_extensions()));
            for x in &mut p {
                x.1 = x.1.map(|(a, b)| (a + first, b + first));
            }
            alone.extend(p);
            let at = c.range.start as u32;
            alone_spans.extend(
                spans(&style::styling(part, default_extensions()).tokens)
                    .into_iter()
                    .map(|(a, b, n)| (a + at, b + at, n)),
            );
        }
        let ours = pieces(&rendered(&nb, &text));
        proptest::prop_assert_eq!(trimmed(ours), trimmed(alone));
        let s: Vec<_> = spans(&styled(&nb, &text).tokens)
            .into_iter()
            .filter(|x| !x.2.starts_with("cell-") && x.2 != "metadata" && x.0 >= layout.header.end as u32)
            .collect();
        proptest::prop_assert_eq!(s, alone_spans);
    }

    /// Whatever is typed, and wherever a definition is, the patch from one
    /// rendering of a notebook to the next makes the next, and carries
    /// only the run of pieces from the first that changed to the last.
    #[test]
    fn a_notebooks_patch_carries_the_pieces_that_changed(
        cells in proptest::collection::vec(0usize..6, 1..8),
        edit in (0usize..8, 0usize..6),
    ) {
        const CELL: [&str; 6] = [
            "A [link][r] and a note.[^n]",
            "[r]: /one\n\n[^n]: The note.",
            "Plain *text*.",
            "[r]: /two",
            "# Same\n\nSee [Same].",
            "",
        ];
        let make = |cells: &[usize]| -> Notebook {
            let cells: Vec<Value> = cells
                .iter()
                .enumerate()
                .map(|(i, &k)| match k {
                    5 => code(&format!("c{i}"), "1 + 1", None, vec![]),
                    _ => md(&format!("m{i}"), CELL[k]),
                })
                .collect();
            Notebook::read(notebook(cells)).unwrap()
        };
        let nb = make(&cells);
        let text = nb.text().to_string();
        let mut next = cells.clone();
        let at = edit.0.min(next.len() - 1);
        next[at] = edit.1;
        let nb2 = make(&next);
        let text2 = nb2.text().to_string();
        let (a, b) = (rendered(&nb, &text), rendered(&nb2, &text2));
        if let Some(p) = render::patch(&a, &b) {
            proptest::prop_assert_eq!(apply(&a, &p), (b.html.clone(), b.blocks.clone()));
            // the first and the last piece sent changed (else they would
            // have been kept)
            let (pa, pb) = (pieces(&a), pieces(&b));
            let (head, tail) = (p.keep[0] as usize, p.keep[1] as usize);
            if head + tail < pb.len() {
                proptest::prop_assert!(head >= pa.len() || pa[head] != pb[head]);
            }
        }
    }
}
