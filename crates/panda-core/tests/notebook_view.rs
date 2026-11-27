//! A notebook as the editor shows it (DESIGN, "Notebooks in the editor"):
//! its text styled and rendered cell by cell, its outputs shown, never
//! run. Every notebook here is made by the test.

use std::borrow::Cow;

use panda_core::notebook::Notebook;
use panda_core::render::{default_extensions, render_notebook};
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
    // and the save reads it so too: the text put back has that cell
    let saved = nb.with_text(&text).unwrap().notebook;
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
    // every piece has lines, in the whole text's lines
    let mut last = 0;
    let mut lines = Vec::new();
    for b in r.blocks.chunks(3) {
        assert!(b[1] > 0, "a piece without lines: {:?}", r.blocks);
        let first = last + b[1];
        last = first + b[2];
        lines.push((first, last));
    }
    let line_of = |needle: &str| text.lines().position(|l| l.contains(needle)).unwrap() as u32 + 1;
    assert_eq!(lines[0], (line_of("# One"), line_of("# One")));
    // the footnotes go with the cell's last piece
    assert!(html.contains("footnotes"), "{html}");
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
