//! A key typed in the middle of a notebook's text, as the server handles
//! it: the text laid out in cells, styled, the styling's patch, the
//! preview and its patch (DESIGN, "Notebooks in the editor", the table of
//! "A key in a notebook"). A made-up notebook of CELLS cells (two Markdown
//! cells to one code cell, about 500 bytes of Markdown each: about 330 bytes a cell, a footnote and
//! a reference link in every tenth defined in another cell); the medians of
//! 21 keys, each a character added to the middle Markdown cell.
//!
//! With `definition`, each key is in the URL of the reference definition
//! that every Markdown cell's quotation refers to (in the fourth cell):
//! every cell's rendering changes.
//!
//!     cargo run --release -p panda-core --example notebook_key [CELLS] [definition]

use std::time::{Duration, Instant};

use panda_core::notebook::Notebook;
use panda_core::{render, style};

fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

/// The notebook's JSON and the text of the middle Markdown cell's mark.
fn notebook(cells: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..cells {
        let cell = if i % 3 == 2 {
            format!(
                "{{\"cell_type\": \"code\", \"execution_count\": null, \"metadata\": {{}}, \"outputs\": [], \"source\": {}}}",
                json_str(&format!("x{i} = {i} * 2\nprint(x{i})"))
            )
        } else {
            let mut s = String::new();
            if i % 6 == 0 {
                s.push_str(&format!("## Part {i}\n\n"));
            }
            s.push_str(&format!(
                "Paragraph {i} has *emphasis*, **strong** words, `code`, a [link](https://example.org/{i}) and $x_{{{i}}}^2$ inline.\nIt goes on for a second line with more text, so that the cell is of a common length.\n\nA second paragraph, with _more_ words in it, a list after it and some ~~struck~~ text.\nIts second line says little more than the first did, at about the same length.\n\n> A quotation of one line, with a [link][r0] to the first reference.\n"
            ));
            if i == cells / 2 || i == cells / 2 + 1 {
                s.push_str("\nMIDDLE here.\n");
            }
            if i % 10 == 0 {
                // a reference and a note whose definitions are in the
                // Markdown cell after this one's next
                s.push_str(&format!("\nSee [the source][r{i}] and a note.[^n{i}]\n"));
            }
            if i % 10 == 3 && i >= 3 {
                let j = i - 3;
                s.push_str(&format!(
                    "\n[r{j}]: https://example.org/ref/{j}\n\n[^n{j}]: The note of paragraph {j}.\n"
                ));
            }
            s.push_str("\n- an item\n- another item\n");
            format!(
                "{{\"cell_type\": \"markdown\", \"metadata\": {{}}, \"source\": {}}}",
                json_str(&s)
            )
        };
        out.push(cell);
    }
    format!(
        "{{\"cells\": [{}], \"metadata\": {{\"kernelspec\": {{\"display_name\": \"Python 3\", \"language\": \"python\", \"name\": \"python3\"}}}}, \"nbformat\": 4, \"nbformat_minor\": 5}}\n",
        out.join(",\n")
    )
    .into_bytes()
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn main() {
    let cells: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(300);
    let nb = Notebook::read(notebook(cells)).unwrap();
    let mut text = nb.text().to_string();
    let md: usize = {
        let layout = nb.layout(&text);
        layout
            .cells
            .iter()
            .filter(|c| c.kind == panda_core::notebook::CellType::Markdown)
            .map(|c| c.range.len())
            .sum()
    };
    let ext = render::default_extensions();
    let at = match std::env::args().nth(2).as_deref() {
        Some("definition") => {
            let def = "[r0]: https://example.org/ref/0";
            text.find(def).unwrap() + def.len()
        }
        _ => text.find("MIDDLE").unwrap() + "MIDDLE".len(),
    };
    let mut old_style = style::notebook(&text, &nb.layout(&text), &|_| None, ext);
    let mut old_render = render::render_notebook(&text, &nb.layout(&text), &mut |_| None, ext);
    let (mut styling, mut preview, mut sent_style, mut sent_preview) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for k in 0..21 {
        text.insert(at + k, 'x');
        let t = Instant::now();
        let layout = nb.layout(&text);
        let s = style::notebook(&text, &layout, &|_| None, ext);
        let sp = style::patch(&old_style.tokens, &s.tokens);
        styling.push(t.elapsed());
        let t = Instant::now();
        let r = render::render_notebook(&text, &layout, &mut |_| None, ext);
        let rp = render::patch(&old_render, &r);
        preview.push(t.elapsed());
        sent_style.push(match &sp {
            Some(p) => serde_json::to_string(&p.tokens).unwrap().len(),
            None => serde_json::to_string(&s.tokens).unwrap().len(),
        });
        sent_preview.push(match &rp {
            Some(p) => p.html.len() + serde_json::to_string(&p.blocks).unwrap().len(),
            None => r.html.len(),
        });
        old_style = s;
        old_render = r;
    }
    sent_style.sort();
    sent_preview.sort();
    println!(
        "{cells} cells, {} KB of text, {} KB of Markdown: styling {:.2} ms (sent {} B), preview {:.2} ms (sent {} B)",
        text.len() / 1000,
        md / 1000,
        median(styling).as_secs_f64() * 1e3,
        sent_style[10],
        median(preview).as_secs_f64() * 1e3,
        sent_preview[10],
    );
    // the whole preview as the page is sent it on opening (`rendered`, as
    // JSON), against the server's bound on it (RENDERED_MAX, 10 MB)
    let whole = serde_json::to_string(&old_render.html).unwrap().len()
        + serde_json::to_string(&old_render.blocks).unwrap().len();
    println!("the whole preview: {:.2} MB as JSON", whole as f64 / 1e6);
}
